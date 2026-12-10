defmodule ControlPlane.GitHub.CodeHost do
  @moduledoc """
  GitHub as a code host: changes are pull requests, checks are check runs. This is where
  GitHub's own shapes (`mergeable_state`, `head.sha`, `base.ref`, the check runs, the
  ruleset, the contents API) are read, so nothing outside answers in them. The review App
  that approves a change is GitHub's alone and is used only by `approve/4`.
  """

  @behaviour ControlPlane.CodeHost

  alias ControlPlane.{Change, ChangeReview, Check, GitHub}

  @impl true
  def capabilities, do: MapSet.new([:approval, :check_rerun, :check_annotations])

  @impl true
  def change(repository, number) do
    with {:ok, pull} <- GitHub.get("repos/#{repository}/pulls/#{number}") do
      {:ok, change_of(pull, number)}
    end
  end

  defp change_of(pull, number) do
    head = pull["head"] || %{}

    %Change{
      number: number,
      url: pull["html_url"],
      state: state(pull["state"]),
      merged: pull["merged"] == true,
      head_sha: head["sha"],
      head_ref: head["ref"],
      head_repository: get_in(head, ["repo", "full_name"]),
      base_ref: get_in(pull, ["base", "ref"]),
      base_sha: get_in(pull, ["base", "sha"]),
      merge_sha: if(pull["merged"] == true, do: pull["merge_commit_sha"]),
      mergeability: mergeability(pull["mergeable_state"])
    }
  end

  defp state("open"), do: :open
  defp state("closed"), do: :closed
  defp state(_), do: :other

  defp mergeability(state) when state in [nil, "unknown"], do: :unknown
  defp mergeability("clean"), do: :clean
  defp mergeability("behind"), do: :behind
  defp mergeability("blocked"), do: :blocked
  defp mergeability("dirty"), do: :conflicted
  defp mergeability("draft"), do: :draft
  defp mergeability(other), do: {:other, to_string(other)}

  @impl true
  def change_files(repository, number, options \\ []) do
    result =
      case options[:pages] do
        :all -> GitHub.get_all("repos/#{repository}/pulls/#{number}/files")
        _ -> GitHub.get("repos/#{repository}/pulls/#{number}/files?per_page=100")
      end

    with {:ok, files} <- result do
      {:ok, for(%{"filename" => name} <- List.wrap(files), do: name)}
    end
  end

  @impl true
  def compare(repository, from, to) do
    with {:ok, compare} <- GitHub.get("repos/#{repository}/compare/#{from}...#{to}") do
      commits =
        for %{"sha" => sha, "commit" => %{"message" => message}} = commit <-
              compare["commits"] || [],
            do: %{sha: sha, message: message, parents: parents(commit)}

      {:ok, %{commits: commits, files: for(file <- compare["files"] || [], do: file["filename"])}}
    end
  end

  @impl true
  def first_parent(repository, commit) do
    with {:ok, found} <- GitHub.get("repos/#{repository}/commits/#{commit}") do
      case parents(found) do
        [first | _] -> {:ok, first}
        [] -> {:ok, nil}
      end
    end
  end

  defp parents(commit), do: for(%{"sha" => sha} <- commit["parents"] || [], do: sha)

  @impl true
  def recent_commits(repository, since) do
    since = since |> DateTime.truncate(:second) |> DateTime.to_iso8601()

    with {:ok, commits} <-
           GitHub.get_all("repos/#{repository}/commits?since=#{since}&per_page=100") do
      {:ok,
       for(
         %{"sha" => sha, "commit" => %{"message" => message} = commit} = entry <- commits,
         do: %{
           sha: sha,
           message: message,
           at: time(get_in(commit, ["committer", "date"]) || get_in(commit, ["author", "date"])),
           author: author(entry),
           parents: parents(entry)
         }
       )}
    end
  end

  # The account that made a commit, when GitHub knows which account it is. An automation is
  # one whose account is of the type `Bot` or whose login ends `[bot]`.
  defp author(%{"author" => %{"login" => login} = account}) when is_binary(login),
    do: %{login: login, bot: account["type"] == "Bot" or String.ends_with?(login, "[bot]")}

  defp author(%{"commit" => %{"author" => %{"name" => name}}}) when is_binary(name),
    do: %{login: nil, bot: String.ends_with?(name, "[bot]")}

  defp author(_), do: nil

  defp time(text) when is_binary(text) do
    case DateTime.from_iso8601(text) do
      {:ok, at, _} -> at
      _ -> nil
    end
  end

  defp time(_), do: nil

  @impl true
  def comment_on_change(repository, number, body) do
    case GitHub.write("POST", "repos/#{repository}/issues/#{number}/comments", ["body=" <> body]) do
      {:ok, %{"html_url" => url}} when is_binary(url) -> {:ok, url}
      {:ok, _} -> :ok
      {:error, message} -> {:error, message}
    end
  end

  @impl true
  def environment(repository), do: ControlPlane.GitHub.environment_for(repository)

  @impl true
  def close_change(repository, number) do
    case GitHub.write("PATCH", "repos/#{repository}/pulls/#{number}", ["state=closed"]) do
      {:ok, _} -> :ok
      {:error, message} -> {:error, message}
    end
  end

  @impl true
  def merge(repository, number, commit) do
    case GitHub.write("PUT", "repos/#{repository}/pulls/#{number}/merge", [
           "merge_method=squash",
           "sha=#{commit}"
         ]) do
      {:ok, _} ->
        :ok

      {:error, message} ->
        # GitHub saying the change cannot be merged (not allowed, conflicting, the head
        # moved) is an answer. Anything else may pass.
        if Regex.match?(~r/HTTP (405|409|422)/, message),
          do: {:refused, message},
          else: {:error, message}
    end
  end

  # GitHub merges the base into the change's branch itself. `expected_head_sha` makes a
  # second caller's request fail once the head has moved, so two passes update once.
  @impl true
  def update_change(repository, number, head) do
    case GitHub.write("PUT", "repos/#{repository}/pulls/#{number}/update-branch", [
           "expected_head_sha=#{head}"
         ]) do
      {:ok, _} ->
        :ok

      {:error, message} ->
        cond do
          Regex.match?(~r/expected head sha/i, message) -> :stale
          Regex.match?(~r/HTTP 422/, message) and message =~ ~r/conflict/i -> {:conflict, message}
          true -> {:error, message}
        end
    end
  end

  # A pull request the branch already has, in any state, is the answer, so a pass that is repeated,
  # or one that follows an executor whose call opened it after all, never opens a second. A person
  # may have merged or closed it before this pass looked: it is still the branch's, and is handed
  # back to be recorded, so that settling finds it merged (done) or closed (abandoned) as for any
  # other. Opening another for a branch whose change merged would be refused, and for one a
  # person closed would reopen what they turned down.
  @impl true
  def open_change(repository, head, base, title, body) do
    with {:ok, {owner, _name}} <- ControlPlane.Repository.fetch(repository),
         {:ok, existing} <-
           GitHub.get(
             "repos/#{repository}/pulls?state=all&head=#{owner}:#{head}" <>
               "&sort=created&direction=desc&per_page=100"
           ) do
      case chosen(existing) do
        %{"html_url" => url, "number" => number} -> {:ok, %{url: url, number: number}}
        nil -> create_change(repository, head, base, title, body)
      end
    end
  end

  # An open one if there is one, else the most recently made (the list is newest first).
  defp chosen(pulls) do
    pulls = for %{"html_url" => _, "number" => _} = pull <- List.wrap(pulls), do: pull
    Enum.find(pulls, &(&1["state"] == "open")) || List.first(pulls)
  end

  defp create_change(repository, head, base, title, body) do
    with {:ok, pull} <-
           GitHub.write("POST", "repos/#{repository}/pulls", [
             "head=#{head}",
             "base=#{base}",
             "title=#{title}",
             "body=#{body}"
           ]) do
      {:ok, %{url: pull["html_url"], number: pull["number"]}}
    end
  end

  @impl true
  def ensure_branch(repository, name) do
    if branch_name?(name) do
      case GitHub.get("repos/#{repository}/git/ref/heads/#{name}") do
        {:ok, %{"object" => %{"sha" => _}}} ->
          {:ok, :exists}

        {:ok, _} ->
          {:error, "GitHub gave no commit for #{name}"}

        {:error, message} ->
          if message =~ "Not Found" or message =~ "HTTP 404",
            do: create_branch(repository, name),
            else: {:error, message}
      end
    else
      {:error, "#{inspect(name)} is not a branch name the control plane makes"}
    end
  end

  defp create_branch(repository, name) do
    with {:ok, %{"default_branch" => default}} when is_binary(default) <-
           GitHub.get("repos/#{repository}"),
         {:ok, %{"object" => %{"sha" => sha}}} <-
           GitHub.get("repos/#{repository}/git/ref/heads/#{default}"),
         {:ok, _} <-
           GitHub.write("POST", "repos/#{repository}/git/refs", [
             "ref=refs/heads/#{name}",
             "sha=#{sha}"
           ]) do
      {:ok, :created}
    else
      {:error, message} -> {:error, message}
      _ -> {:error, "GitHub did not say what the default branch of #{repository} is"}
    end
  end

  # What git accepts in the common case, and nothing that could be read as an option or climb out
  # of a path.
  defp branch_name?(name) do
    is_binary(name) and name =~ ~r"\A[A-Za-z0-9_][A-Za-z0-9_.\/-]{0,199}\z" and
      not String.contains?(name, ["..", "//"]) and not String.ends_with?(name, [".", "/"])
  end

  @impl true
  def reviews(repository, number) do
    with {:ok, reviews} <- GitHub.get_all("repos/#{repository}/pulls/#{number}/reviews") do
      {:ok,
       for review <- reviews do
         %ChangeReview{
           author: get_in(review, ["user", "login"]),
           state: review["state"],
           commit: review["commit_id"]
         }
       end}
    end
  end

  # Approved once for a head commit however often it is asked: the review App's own earlier
  # approval of this commit stands, and an approval of another commit is not this one's.
  @impl true
  def approve(repository, number, commit, body) do
    case ControlPlane.GitHubApp.token(:review_app, repository) do
      :disabled ->
        :disabled

      {:error, message} ->
        {:error, message}

      {:ok, %{token: token, login: login}} ->
        with {:ok, reviews} <- reviews(repository, number) do
          if Enum.any?(reviews, &approved_by?(&1, login, commit)),
            do: :approved,
            else: submit(repository, number, commit, body, token)
        end
    end
  end

  defp approved_by?(review, login, commit),
    do: review.author == login and review.state == "APPROVED" and review.commit == commit

  defp submit(repository, number, commit, body, token) do
    case GitHub.write(
           "POST",
           "repos/#{repository}/pulls/#{number}/reviews",
           ["event=APPROVE", "commit_id=#{commit}", "body=#{body}"],
           token: token
         ) do
      {:ok, _} -> :submitted
      {:error, message} -> {:error, message}
    end
  end

  @impl true
  def required_checks(repository, branch) do
    with {:ok, rules} <- GitHub.get("repos/#{repository}/rules/branches/#{branch}") do
      contexts =
        for %{
              "type" => "required_status_checks",
              "parameters" => %{"required_status_checks" => checks}
            } <-
              rules,
            %{"context" => context} <- checks,
            uniq: true,
            do: context

      {:ok, contexts}
    end
  end

  @impl true
  def checks(repository, commit) do
    with {:ok, runs} <-
           GitHub.get("repos/#{repository}/commits/#{commit}/check-runs?per_page=100") do
      {:ok, for(run <- runs["check_runs"] || [], do: check_of(run))}
    end
  end

  defp check_of(run) do
    output = run["output"] || %{}

    %Check{
      id: run["id"],
      name: run["name"],
      state: if(run["status"] == "completed", do: :completed, else: :running),
      conclusion: run["conclusion"],
      title: output["title"],
      summary: output["summary"],
      suite: (run["check_suite"] || %{})["id"],
      started_at: time(run["started_at"]),
      completed_at: time(run["completed_at"])
    }
  end

  @impl true
  def check_log(repository, id), do: GitHub.text("repos/#{repository}/actions/jobs/#{id}/logs")

  @impl true
  def check_annotations(repository, id) do
    case GitHub.get("repos/#{repository}/check-runs/#{id}/annotations") do
      {:ok, annotations} when is_list(annotations) ->
        {:ok, for(%{"message" => message} <- annotations, is_binary(message), do: message)}

      {:ok, _} ->
        {:ok, []}

      {:error, message} ->
        {:error, message}
    end
  end

  @impl true
  def rerun_check(repository, id),
    do: ok(GitHub.write("POST", "repos/#{repository}/actions/jobs/#{id}/rerun", []))

  @impl true
  def file(repository, path, ref),
    do: GitHub.raw("repos/#{repository}/contents/#{path}?ref=#{ref}")

  @impl true
  def directory(repository, path, ref) do
    case GitHub.get("repos/#{repository}/contents/#{path}?ref=#{ref}") do
      {:ok, entries} when is_list(entries) ->
        {:ok, for(%{"type" => type, "name" => name} <- entries, do: %{name: name, type: type})}

      {:ok, _} ->
        {:error, :not_a_list}

      {:error, message} ->
        {:error, message}
    end
  end

  @doc "The endpoint that says what a login may do in a repository."
  def permission_endpoint(repo, login), do: "repos/#{repo}/collaborators/#{login}/permission"

  @impl true
  def permission(repository, login) do
    case GitHub.get(permission_endpoint(repository, login)) do
      {:ok, %{"permission" => "admin"}} -> {:ok, :admin}
      {:ok, %{"permission" => "maintain"}} -> {:ok, :maintain}
      {:ok, %{"permission" => "write"}} -> {:ok, :write}
      {:ok, %{"permission" => "read"}} -> {:ok, :read}
      {:ok, _} -> {:ok, :none}
      {:error, message} -> if message =~ "404", do: {:ok, :none}, else: {:error, message}
    end
  end

  defp ok({:ok, _}), do: :ok
  defp ok({:error, message}), do: {:error, message}
end
