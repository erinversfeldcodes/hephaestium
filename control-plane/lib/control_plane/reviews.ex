defmodule ControlPlane.Reviews do
  @moduledoc """
  Asking for reviews of a pull request (ADR 0025).

  For a repository that opted in (`HEPH_REVIEWS`), a pull request whose checks are all
  green is read by the lenses its change needs, each at the commit that is its head.
  The files it changes and its manifest at that commit say which lenses, through
  `heph lenses`; each lens's text is read from the Athenaeum release the operator
  pinned (`HEPH_ATHENAEUM_REF`), never from anywhere a pull request can change. A
  review is a workload: the workload that opened the pull request again, on the head
  commit, with a `review` section, and that workload as its parent.

  A review is asked for once for a pull request, a head commit and a lens, however
  often this is called. A lens whose text is not there is reported and does not stop
  the others; anything that may pass (GitHub or `heph` failing, the manifest not
  readable) is an error, and nothing is asked for.
  """

  import Ecto.Query
  import ControlPlane.WorkloadKind.Query, only: [repeat?: 1]

  alias ControlPlane.{
    Calibration,
    CodeHost,
    Finding,
    Programs,
    Repo,
    Workload,
    Workloads,
    Config,
    WorkloadView
  }

  @athenaeum "erinversfeldcodes/athenaeum"

  @type result :: %{
          requested: [String.t()],
          existing: [String.t()],
          missing: [String.t()],
          unpacked: [String.t()],
          unowned: [String.t()]
        }

  @doc "Whether reviews are asked for on this repository's pull requests."
  @spec enabled?(String.t()) :: boolean()
  def enabled?(repository), do: repository in Config.list(:settle, :reviews)

  @doc "Whether a workload is a review."
  @spec review?(%Workload{}) :: boolean()
  def review?(%Workload{workload: %{"review" => _}}), do: true
  def review?(_), do: false

  @doc """
  Ask for the reviews the pull request needs at its head commit, as far as they
  have not been asked for.
  """
  @spec request(%Workload{}, String.t(), String.t()) ::
          {:ok, result()} | {:error, String.t()}
  def request(%Workload{} = workload, sha, number) do
    repository = workload.repository

    with {:ok, ref} <- athenaeum_ref(),
         {:ok, changed} <- changed_files(repository, number),
         {:ok, manifest} <- manifest(repository, sha),
         {:ok, plan} <- lenses(manifest, changed),
         {:ok, plan} <- with_universal(plan, changed, ref),
         {:ok, texts, missing} <- lens_texts(plan["lenses"], ref) do
      asked(workload, sha, number, texts, missing, plan, ref)
    end
  end

  @doc """
  What the verdicts of the reviews at this head commit say, for the lenses `asked`
  names, in this order of what matters:

    * `{:revise, findings}`: a lens that blocks found something that blocks;
    * `{:blocked, reasons}`: a lens that blocks could not review, so there is no
      approval (its run did not end well, it left no verdict, or it has no text);
    * `{:pending, lenses}`: a review is still to end;
    * `{:approved, lines}`: every lens that blocks approved, and the lines say what
      each lens said, and what no lens looked at;
    * `{:person_must_approve, lines}`: nothing blocks, but a lens that could be trusted to
      approve alone is below its calibration threshold (where the repository names it), so
      its approval is advisory and a person decides.

  A lens whose own text says `blocking: false` is advisory: it is waited for and
  reported, and what it says never stops the change. A verdict for another commit is
  never read here, because the reviews are looked up at this one.
  """
  @spec assess(%Workload{}, String.t(), String.t(), result()) ::
          {:revise, [map()]}
          | {:blocked, [{String.t(), String.t()}]}
          | {:pending, [String.t()]}
          | {:approved, [String.t()]}
          | {:person_must_approve, [String.t()]}
  def assess(%Workload{} = workload, number, sha, asked) do
    found = reviews_at(workload.repository, number, sha)

    lenses =
      (asked.requested ++ asked.existing)
      |> Enum.uniq()
      |> Enum.sort()
      |> Enum.map(&{&1, lens_state(found[&1], &1, sha)})

    missing = for pack <- asked.missing, do: {pack, {:blocking, {:could_not, "no lens text"}}}
    all = lenses ++ missing

    revise =
      for {pack, {:blocking, {:said, verdict}}} <- all,
          verdict["verdict"] != "approved",
          finding <- verdict["findings"] || [],
          finding["blocking"] == true,
          do: %{lens: pack, finding: finding}

    # A lens that blocks and did not say `approved` is no approval, whether or not it
    # named a finding that blocks: a verdict of `failed`, or `needs_revision` with only
    # findings that do not block, is not a yes.
    blocked =
      for(
        {pack, {:blocking, {:could_not, why}}} <- all,
        do: {pack, why}
      ) ++
        for(
          {pack, {:blocking, {:said, verdict}}} <- all,
          verdict["verdict"] != "approved",
          do: {pack, "its verdict was #{verdict["verdict"]} and it named no finding that blocks"}
        )

    pending = for {pack, {_, :pending}} <- all, do: pack
    uncalibrated = for {pack, {:uncalibrated, _}} <- all, do: pack

    cond do
      revise != [] -> {:revise, revise}
      blocked != [] -> {:blocked, blocked}
      pending != [] -> {:pending, pending}
      uncalibrated != [] -> {:person_must_approve, summary(all, asked)}
      true -> {:approved, summary(all, asked)}
    end
  end

  @doc """
  The earlier head commits of the pull request whose reviews blocked it, newest first, each with
  the findings that blocked. A head that was only approved, or is still being read, is not one.
  """
  @spec refused_heads(%Workload{}, String.t(), String.t()) :: [{String.t(), [map()]}]
  def refused_heads(%Workload{} = workload, number, sha) do
    number = to_string(number)

    rows =
      Repo.all(
        from(w in Workload,
          where:
            w.repository == ^workload.repository and not repeat?(w.provenance) and
              fragment("?->'review'->>'pullRequestNumber' = ?", w.workload, ^number) and
              fragment("?->'repository'->>'baseCommit' <> ?", w.workload, ^sha),
          order_by: [desc: w.inserted_at, desc: w.id]
        )
      )

    lenses = Enum.group_by(rows, &head/1, &WorkloadView.lens/1)

    for head <- rows |> Enum.map(&head/1) |> Enum.uniq(),
        asked = %{
          requested: [],
          existing: lenses[head],
          missing: [],
          unpacked: [],
          unowned: []
        },
        {:revise, findings} <- [assess(workload, number, head, asked)],
        do: {head, findings}
  end

  defp head(%Workload{workload: %{"repository" => %{"baseCommit" => head}}}), do: head

  # Whether a lens blocks, and what its review came to.
  defp lens_state(nil, _pack, _sha),
    do: {:blocking, {:could_not, "its review was never asked for"}}

  defp lens_state(%Workload{} = review, pack, sha) do
    kind =
      cond do
        not blocks?(review) -> :advisory
        # A lens whose judgements a person's labels show to be wrong too often cannot block, and
        # cannot approve alone: it is read as advisory and the approval is left to a person.
        uncalibrated?(review, pack) -> :uncalibrated
        true -> :blocking
      end

    outcome =
      cond do
        review.state not in Workloads.terminal_states() ->
          :pending

        review.state == "completed" ->
          case review.record do
            %{"review" => %{"verdict" => verdict, "commit" => ^sha, "lens" => ^pack} = said}
            when verdict in ["approved", "needs_revision", "failed"] ->
              {:said, said}

            _ ->
              {:could_not, "it completed with no verdict in its record"}
          end

        true ->
          {:could_not, "its review ended #{review.state}" <> reason(review.reason)}
      end

    {kind, outcome}
  end

  defp uncalibrated?(%Workload{} = review, pack) do
    %{model: model, version: version} = Calibration.made_under(review)
    Calibration.uncalibrated?(review.repository, pack, model, version)
  end

  defp reason(reason) when reason in [nil, ""], do: ""
  defp reason(reason), do: ": #{reason}"

  # A lens says in its own front matter whether it blocks. Without it, it does.
  defp blocks?(%Workload{workload: %{"review" => %{"lensDocument" => text}}}) do
    case Regex.run(~r/\A---\n(.*?)\n---/s, text) do
      [_, front] -> not Regex.match?(~r/^blocking:\s*false\s*$/m, front)
      _ -> true
    end
  end

  defp blocks?(_), do: true

  defp summary(all, asked) do
    lines =
      for {pack, {kind, outcome}} <- all do
        "- #{pack}: " <> said(kind, outcome)
      end

    lines ++
      for(
        {text, items} <- [
          {"No lens applied to the components", asked.unpacked},
          {"No component owns the files", asked.unowned}
        ],
        items != [],
        do: "#{text}: #{Enum.join(items, ", ")}."
      )
  end

  defp said(:blocking, {:said, verdict}), do: verdict["verdict"]

  defp said(:advisory, {:said, verdict}),
    do: "#{verdict["verdict"]} (advisory, so it did not block)"

  defp said(:uncalibrated, {:said, verdict}),
    do:
      "#{verdict["verdict"]} (below its calibration threshold, so it is advisory and a person must approve)"

  defp said(kind, {:could_not, why}),
    do:
      "no verdict, #{why}" <>
        if(kind in [:advisory, :uncalibrated], do: " (advisory, so it did not block)", else: "")

  defp said(_kind, :pending), do: "still running"

  # The newest review of each lens at this pull request and head commit.
  defp reviews_at(repository, number, sha) do
    number = to_string(number)

    Repo.all(
      from(w in Workload,
        where:
          w.repository == ^repository and not repeat?(w.provenance) and
            fragment("?->'review'->>'pullRequestNumber' = ?", w.workload, ^number) and
            fragment("?->'repository'->>'baseCommit' = ?", w.workload, ^sha),
        order_by: [asc: w.inserted_at, asc: w.id]
      )
    )
    |> Map.new(&{WorkloadView.lens(&1), &1})
  end

  defp athenaeum_ref do
    case Config.athenaeum_ref() do
      {:ok, ref} ->
        {:ok, ref}

      :error ->
        {:error, "HEPH_ATHENAEUM_REF is not set, so there is no release to read the lenses from"}
    end
  end

  defp changed_files(repository, number) do
    case CodeHost.change_files(repository, number, pages: :all) do
      {:ok, files} -> {:ok, files}
      {:error, message} -> {:error, "could not read the pull request's files: #{message}"}
    end
  end

  defp manifest(repository, sha) do
    case CodeHost.file(repository, ".athenaeum/manifest.toml", sha) do
      {:ok, text} -> {:ok, text}
      {:error, message} -> {:error, "could not read the manifest at #{sha}: #{message}"}
    end
  end

  # heph reads the manifest from a file and the changed files from its arguments, and
  # says what each lens needs, and what no lens will look at, as one line of JSON.
  defp lenses(_manifest, []), do: {:ok, %{"lenses" => [], "unpacked" => [], "unowned" => []}}

  defp lenses(manifest, changed) do
    path = Path.join(System.tmp_dir!(), "heph-manifest-#{System.unique_integer([:positive])}")

    try do
      File.write!(path, manifest)
      arguments = ["lenses", "--manifest", path | Enum.flat_map(changed, &["--changed", &1])]

      with {:ok, output} <- heph(arguments),
           {:ok, %{"lenses" => lenses} = plan} when is_list(lenses) <- Jason.decode(output) do
        {:ok, plan}
      else
        {:error, message} when is_binary(message) -> {:error, message}
        _ -> {:error, "heph did not say which lenses the change needs"}
      end
    after
      File.rm(path)
    end
  end

  # The lenses a component cannot name: a lens says in its own front matter that it
  # `applies: always`, and is then asked for on every change that is reviewed, once, beside
  # the ones the diff selected (#135). A change with no changed files has nothing to
  # review, and asks for nothing; a change whose files select no lens (they belong to a
  # component that names no pack, or to none) is exactly the case for them, and gets
  # them. The release's packs are listed, and each lens read, so a listing or a lens
  # that cannot be read means nothing is asked for until it can be.
  defp with_universal(plan, [], _ref), do: {:ok, plan}

  defp with_universal(%{"lenses" => selected} = plan, _changed, ref) do
    chosen = for %{"pack" => pack} <- selected, do: pack

    with {:ok, packs} <- pack_names(ref) do
      results =
        for pack <- packs, pack not in chosen do
          case CodeHost.file(@athenaeum, "packs/#{pack}/review.md", ref) do
            {:ok, text} -> if applies_always?(text), do: {:ok, pack}, else: :no
            {:error, message} -> if message =~ "404", do: :no, else: {:error, pack, message}
          end
        end

      case Enum.find(results, &match?({:error, _, _}, &1)) do
        {:error, pack, message} ->
          {:error, "could not read the #{pack} lens from #{@athenaeum} at #{ref}: #{message}"}

        nil ->
          extra = for {:ok, pack} <- results, do: %{"pack" => pack, "components" => []}
          {:ok, %{plan | "lenses" => selected ++ extra}}
      end
    end
  end

  @doc false
  def pack_names(ref) do
    case CodeHost.directory(@athenaeum, "packs", ref) do
      {:ok, entries} ->
        {:ok,
         for(
           %{type: "dir", name: name} <- entries,
           is_binary(name) and Regex.match?(~r/\A[a-z0-9][a-z0-9-]{0,40}\z/, name),
           do: name
         )}

      {:error, :not_a_list} ->
        {:error, "could not list the lenses of #{@athenaeum} at #{ref}: not a list of packs"}

      {:error, message} ->
        {:error, "could not list the lenses of #{@athenaeum} at #{ref}: #{message}"}
    end
  end

  # Only the front matter counts: `applies: always`, with any spaces around it.
  defp applies_always?(text) do
    case Regex.run(~r/\A---\n(.*?)\n---/s, text) do
      [_, front] -> Regex.match?(~r/^applies:[ \t]*always[ \t]*$/m, front)
      _ -> false
    end
  end

  defp heph(arguments) do
    command = Config.get(:intake, :heph, "heph")

    if Programs.allowed?(command) do
      errors = Path.join(System.tmp_dir!(), "heph-errors-#{System.unique_integer([:positive])}")

      try do
        case System.cmd("/bin/sh", [
               "-c",
               ~s(errors=$1; shift; exec "$@" 2>"$errors"),
               "sh",
               errors,
               command | arguments
             ]) do
          {output, 0} -> {:ok, output}
          {output, _} -> {:error, String.trim(output <> " " <> read(errors))}
        end
      after
        File.rm(errors)
      end
    else
      {:error, Programs.refusal(command)}
    end
  rescue
    error in ErlangError -> {:error, "heph could not be run: #{inspect(error.original)}"}
  end

  defp read(path) do
    case File.read(path) do
      {:ok, text} -> text
      {:error, _} -> ""
    end
  end

  # Each lens's text. A text that is not there is missing; one that could not be read
  # for any other reason may be there, so nothing is asked for until it can be.
  defp lens_texts(lenses, ref) do
    results =
      for %{"pack" => pack} <- lenses do
        case CodeHost.file(@athenaeum, "packs/#{pack}/review.md", ref) do
          {:ok, text} ->
            {:ok, pack, text}

          {:error, message} ->
            if message =~ "404", do: {:missing, pack}, else: {:error, pack, message}
        end
      end

    case Enum.find(results, &match?({:error, _, _}, &1)) do
      {:error, pack, message} ->
        {:error, "could not read the #{pack} lens from #{@athenaeum} at #{ref}: #{message}"}

      nil ->
        {:ok, for({:ok, pack, text} <- results, do: {pack, text}),
         for({:missing, pack} <- results, do: pack)}
    end
  end

  defp asked(workload, sha, number, texts, missing, plan, ref) do
    {existing, wanted} =
      Enum.split_with(texts, fn {pack, _} -> settled?(workload, number, sha, pack) end)

    earlier = earlier_findings(workload, number, sha)

    results =
      for {pack, text} <- wanted do
        {pack,
         Workloads.start_review(
           workload,
           review(workload, sha, number, pack, text, Map.get(earlier, pack, [])),
           athenaeum_ref: ref
         )}
      end

    case Enum.find(results, &match?({_, {:error, _}}, &1)) do
      {pack, {:error, reason}} ->
        {:error, "could not ask for the #{pack} review: #{inspect(reason)}"}

      nil ->
        {:ok,
         %{
           requested: for({pack, _} <- results, do: pack) |> Enum.sort(),
           existing: for({pack, _} <- existing, do: pack) |> Enum.sort(),
           missing: Enum.sort(missing),
           unpacked: plan["unpacked"] || [],
           unowned: plan["unowned"] || []
         }}
    end
  end

  # What each lens found that blocked an earlier head of this pull request, as the checks a
  # revision is told, so a review of a revised head can be asked whether each was resolved.
  defp earlier_findings(workload, number, sha) do
    for {_head, findings} <- refused_heads(workload, number, sha),
        %{lens: lens, finding: finding} <- findings,
        reduce: %{} do
      acc ->
        check = %{
          "name" => "#{lens} review: #{finding["title"]}",
          "result" => "needs_revision",
          "excerpt" => Finding.text(finding)
        }

        Map.update(acc, lens, [check], &(&1 ++ [check]))
    end
  end

  defp review(workload, sha, number, pack, text, earlier) do
    workload.workload
    |> Map.put("id", Ecto.UUID.generate())
    # A review is a read of its own: it neither revises nor reads under lenses, and nothing
    # of how the change was read before it was pushed is given to it.
    |> Map.drop(["revision", "lenses", "prepushRounds", "diagnose", "knownCauses"])
    |> put_in(["repository", "baseCommit"], sha)
    |> Map.put(
      "review",
      review_of(workload.repository, number, pack, text, earlier)
      |> put_gate_results(gate_results(workload, sha))
    )
  end

  # What each gate came to is given to the reviewer only where the run that is asked about pushed
  # this very commit: its gates read that commit and no other. Where it did not, or kept none, the
  # reviewer is told that none were supplied and does not run them to find out.
  defp gate_results(
         %Workload{record: %{"pullRequest" => %{"commit" => sha}, "gates" => gates}},
         sha
       )
       when is_list(gates) do
    for %{"name" => name} = gate <- gates, is_binary(name) do
      result = if is_map(gate["result"]), do: gate["result"], else: %{}

      %{
        "name" => name,
        "outcome" => if(is_binary(result["outcome"]), do: result["outcome"], else: ""),
        "output" => if(is_binary(gate["output"]), do: gate["output"], else: "")
      }
    end
  end

  defp gate_results(_workload, _sha), do: []

  defp put_gate_results(review, []), do: review
  defp put_gate_results(review, results), do: Map.put(review, "gateResults", results)

  # The earlier findings are left out when there are none, so a first review is as it was.
  defp review_of(repository, number, pack, text, earlier) do
    review = %{
      "pullRequestNumber" => to_string(number),
      "pullRequestUrl" => "https://github.com/#{repository}/pull/#{number}",
      "lens" => pack,
      "lensDocument" => text
    }

    if earlier == [], do: review, else: Map.put(review, "earlierFindings", earlier)
  end

  # A lens at a commit needs no new ask when a review of it is under way or gave a verdict, or
  # when it has already been asked as often as it will be. A review that ended with no verdict
  # (it crashed, left no file, hit a usage limit, timed out) told us nothing about the change,
  # so it is asked again, and only a person's cancel is left as it is.
  #
  # One ask and two more. From the hosted database, 2026-11-24 05:27 to 2026-11-29 03:30
  # UTC: 372 review runs, 11 of which failed or timed out (3%), and for 3 of those 11 a later
  # run of the same lens at the same commit completed. So the extra cost is at most two review
  # runs for about 3% of reviews. A failure with an outside cause (a crash, a timeout) may pass
  # on another run, so more than one retry is allowed, while a lens that fails for a reason of
  # its own costs at most two extra agent sessions at that commit, not one on every settle
  # pass. The count is of the reviews stored, so it survives a restart, and of those since the
  # ticket was last resumed, so a person who resumes it is asking for a fresh try.
  @asks 3

  defp settled?(workload, number, sha, pack) do
    case reviews_of_lens(workload, number, sha, pack) do
      [] ->
        false

      reviews ->
        newest = List.last(reviews)
        # A review the usage limit refused was never an ask the lens could answer.
        since =
          Enum.reject(
            reviews,
            &(&1.state == "limited" or before_resume?(&1, workload.resumed_for))
          )

        cond do
          answered_by_revision?(workload, number, sha, newest, pack) -> false
          true -> not no_verdict?(newest, pack, sha) or length(since) >= @asks
        end
    end
  end

  # A lens that blocked this head is read again once a revision of the head has ended after its
  # verdict: the revision may have pushed nothing and only answered the finding in the pull
  # request's description, which no new commit would show. The new review is newer than the
  # revision, so this asks once for each revision, and the revisions already have a budget. A
  # lens that approved, or that does not block, is left as it was.
  defp answered_by_revision?(workload, number, sha, newest, pack) do
    blocked? =
      newest.state == "completed" and
        match?(
          %{"review" => %{"verdict" => v, "commit" => ^sha, "lens" => ^pack}}
          when v in ["needs_revision", "failed"],
          newest.record
        ) and blocks?(newest)

    blocked? and
      Repo.exists?(
        from(w in revisions_ended_on(workload, number, sha),
          where: w.inserted_at > ^newest.inserted_at
        )
      )
  end

  @doc "Whether any review of this pull request was ever asked for."
  @spec asked?(%Workload{}, String.t() | integer()) :: boolean()
  def asked?(%Workload{} = workload, number) do
    Repo.exists?(
      from(w in Workload,
        where:
          w.repository == ^workload.repository and
            fragment("?->'review'->>'pullRequestNumber' = ?", w.workload, ^to_string(number))
      )
    )
  end

  @doc """
  Whether a revision of this pull request that began at `sha` has completed. When `sha` is
  still the head, it pushed nothing: whatever it had to say is in the pull request's
  description, which only a lens reading the head again can see.
  """
  @spec revised_without_a_push?(%Workload{}, String.t(), String.t()) :: boolean()
  def revised_without_a_push?(%Workload{} = workload, number, sha),
    do: Repo.exists?(revisions_ended_on(workload, number, sha))

  defp revisions_ended_on(workload, number, sha) do
    from(w in Workload,
      where:
        w.repository == ^workload.repository and w.state == "completed" and
          fragment("?->'revision'->>'pullRequestNumber' = ?", w.workload, ^to_string(number)) and
          fragment("?->'repository'->>'baseCommit' = ?", w.workload, ^sha)
    )
  end

  defp before_resume?(_review, nil), do: false

  defp before_resume?(review, resumed_for),
    do: DateTime.compare(review.inserted_at, resumed_for) == :lt

  # Whether a review ended without a verdict that names this commit and this lens.
  defp no_verdict?(%Workload{state: "cancelled"}, _pack, _sha), do: false

  defp no_verdict?(%Workload{state: state} = review, pack, sha) do
    cond do
      state not in Workloads.terminal_states() ->
        false

      state == "completed" ->
        not match?(
          %{"review" => %{"verdict" => v, "commit" => ^sha, "lens" => ^pack}}
          when v in ["approved", "needs_revision", "failed"],
          review.record
        )

      true ->
        true
    end
  end

  defp reviews_of_lens(workload, number, sha, pack) do
    number = to_string(number)

    Repo.all(
      from(w in Workload,
        where:
          w.repository == ^workload.repository and not repeat?(w.provenance) and
            fragment("?->'review'->>'lens' = ?", w.workload, ^pack) and
            fragment("?->'review'->>'pullRequestNumber' = ?", w.workload, ^number) and
            fragment("?->'repository'->>'baseCommit' = ?", w.workload, ^sha),
        order_by: [asc: w.inserted_at, asc: w.id]
      )
    )
  end
end
