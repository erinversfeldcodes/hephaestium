defmodule ControlPlane.AimCheck do
  @moduledoc """
  Whether a pull request moved the aim its ticket states (`ControlPlane.Aim`), settled from what
  the pull request's own check printed and what the base's last run of the same check printed.

  It is said once for each head of the pull request, on the pull request: that the figure moved
  as intended, that it did not, or that it could not be read. A figure that could not be read is
  said plainly and is never taken for a move. A figure that did not move does not by itself stop a
  merge; it is kept on the workload, and a later revision of the pull request is handed it as a
  finding beside what else it was made for. A ticket with no aim is not looked at.
  """

  require Logger

  alias ControlPlane.{Aim, Check, CodeHost, Workload, Workloads}

  # The log's tail is where a check prints its summary; a figure far from it is not read.
  @read_bytes 400_000

  @doc """
  Look at the aim of the workload's ticket for the pull request's current head, and say what is
  found on the pull request if it has not been said for that head. Always `:ok`: what cannot be
  said now is looked at again on the next pass, and nothing here ends or holds a settle.
  """
  @spec look(%Workload{}, map(), term()) :: :ok
  def look(%Workload{} = workload, %{state: :open, merged: false, head_sha: head} = pull, number)
      when is_binary(head) do
    if Map.has_key?(workload.aims || %{}, head) do
      :ok
    else
      case Aim.parse(body(workload)) do
        {:ok, nil} -> :ok
        {:ok, aim} -> read_and_say(workload, aim, pull, number)
        {:error, message} -> say(workload, head, number, {:unreadable, message})
      end
    end
  rescue
    exception ->
      Logger.error(
        "could not check the aim of ticket #{workload.ticket_number}: " <>
          Exception.message(exception)
      )

      :ok
  end

  def look(_workload, _pull, _number), do: :ok

  defp body(%Workload{workload: %{"ticket" => %{"body" => body}}}), do: body
  defp body(_workload), do: nil

  # Nothing is said while the check is still to finish: the figure is not there to read yet.
  defp read_and_say(workload, %{source: {:check, name}} = aim, pull, number) do
    case CodeHost.checks(workload.repository, pull.head_sha) do
      {:ok, runs} ->
        case Map.get(newest(runs), name) do
          %Check{state: :completed} = run ->
            before =
              if limit?(aim),
                do: {:error, "is not needed"},
                else: base_figure(workload, aim, pull)

            now = check_figure(workload, aim, run)
            say(workload, pull.head_sha, number, Aim.judge(aim, before, now))

          %Check{} ->
            :ok

          nil ->
            if runs != [] and Enum.all?(runs, &(&1.state == :completed)),
              do:
                say(
                  workload,
                  pull.head_sha,
                  number,
                  {:unreadable,
                   "#{Aim.describe(aim)}: there is no run of the check `#{name}` on this commit."}
                ),
              else: :ok
        end

      {:error, message} ->
        Logger.warning("could not list the checks to read the aim: #{inspect(message)}")
        :ok
    end
  end

  defp read_and_say(workload, %{source: {:file, path}} = aim, pull, number) do
    before =
      if limit?(aim),
        do: {:error, "is not needed"},
        else: file_figure(workload, aim, path, pull.base_ref || "main", "the base branch")

    now = file_figure(workload, aim, path, pull.head_sha, "this commit")
    say(workload, pull.head_sha, number, Aim.judge(aim, before, now))
  end

  defp limit?(%{direction: {_, _}}), do: true
  defp limit?(_aim), do: false

  defp newest(runs) do
    runs
    |> Enum.group_by(& &1.name)
    |> Map.new(fn {name, rs} -> {name, Enum.max_by(rs, & &1.id)} end)
  end

  # The pull request's run: its log, and where the log cannot give a figure, what the check
  # printed as its own title and summary.
  defp check_figure(workload, aim, %Check{} = run) do
    summary = Enum.join(Enum.filter([run.title, run.summary], &is_binary/1), "\n")

    case CodeHost.check_log(workload.repository, run.id) do
      {:ok, log} ->
        case Aim.read(clean(log), aim) do
          {:ok, _} = found -> found
          {:error, why} -> from_summary(summary, aim, "what the check printed: #{why}")
        end

      {:error, message} ->
        from_summary(summary, aim, "the check's log could not be read (#{short(message)})")
    end
  end

  defp from_summary(summary, aim, why) do
    case Aim.read(summary, aim) do
      {:ok, _} = found -> found
      {:error, _} -> {:error, why}
    end
  end

  defp base_figure(workload, aim, pull) do
    base = pull.base_ref || "main"
    name = elem(aim.source, 1)

    case CodeHost.checks(workload.repository, base) do
      {:ok, runs} ->
        case Map.get(newest(runs), name) do
          %Check{state: :completed} = run ->
            case check_figure(workload, aim, run) do
              {:ok, _} = found -> found
              {:error, why} -> {:error, "the base's last run of the check: #{why}"}
            end

          _ ->
            {:error,
             "there is no finished run of the check `#{name}` on the base branch `#{base}`"}
        end

      {:error, message} ->
        {:error, "the base branch's checks could not be listed (#{short(message)})"}
    end
  end

  defp file_figure(workload, aim, path, ref, where) do
    case CodeHost.file(workload.repository, path, ref) do
      {:ok, text} ->
        case Aim.read(text, aim) do
          {:ok, _} = found -> found
          {:error, why} -> {:error, "the file `#{path}` on #{where}: #{why}"}
        end

      {:error, message} ->
        {:error, "the file `#{path}` could not be read on #{where} (#{short(message)})"}
    end
  end

  defp short(message), do: message |> to_string() |> String.slice(0, 160)

  defp clean(log) do
    log
    |> String.slice(-@read_bytes, @read_bytes)
    |> String.replace(~r/\e\[[0-9;]*[A-Za-z]/, "")
  end

  # Said once for the head: the right to say it is taken first, and given back when the comment
  # cannot be written, so the next pass tries again and a head is never said twice.
  defp say(workload, head, number, {state, text}) do
    case Workloads.claim_aim(workload.id, head) do
      :already ->
        :ok

      :ok ->
        :ok = Workloads.keep_aim(workload.id, head, Atom.to_string(state), text)

        case CodeHost.comment_on_change(workload.repository, number, comment(state, head, text)) do
          :ok ->
            :ok

          {:ok, _url} ->
            :ok

          {:error, message} ->
            Workloads.release_aim(workload.id, head)
            Logger.warning("could not comment on #{workload.repository}##{number}: #{message}")
            :ok
        end
    end
  end

  defp comment(state, head, text) do
    "**Hephaestium:** the ticket's aim, against what the checks of `#{String.slice(head, 0, 7)}` printed: " <>
      verdict(state) <> "\n\n" <> text <> trailer(state)
  end

  defp verdict(:moved), do: "**moved as intended**."
  defp verdict(:did_not_move), do: "**did not move**."
  defp verdict(:unreadable), do: "**could not be read**, so the aim is not shown to be met."

  defp trailer(:did_not_move),
    do:
      "\n\nThis does not stop a merge. If the pull request is revised, the run is told that the aim was not met."

  defp trailer(_state), do: ""

  @doc """
  The findings a revision of this workload's pull request is handed, as the failures a revision
  carries: the aim, when it did not move for the head the revision starts from. None otherwise.
  """
  @spec findings(Ecto.UUID.t(), String.t() | nil) :: [map()]
  def findings(workload_id, head) when is_binary(head) do
    case Workloads.get(workload_id) do
      %Workload{aims: %{^head => %{"state" => "did_not_move", "text" => text}}} = workload ->
        [
          %{
            "name" => "aim: the ticket's figure",
            "result" => "did_not_move",
            "excerpt" =>
              "The ticket states a measurable aim, and this pull request's own checks show it was not met. " <>
                text <> " " <> instruction(unmoved_heads(workload))
          }
        ]

      _ ->
        []
    end
  end

  def findings(_workload_id, _head), do: []

  # A change of approach is the revision made after a head on which the figure did not move; a
  # run that has made two without the figure moving has no third of the same kind to make.
  @most_changes_of_approach 2

  defp instruction(unmoved) when unmoved > @most_changes_of_approach do
    "The figure has not moved on #{unmoved} heads of this pull request, after #{unmoved - 1} changes of approach. Make no further change of the same kind: end blocked, writing `blocked: ` and the figures before and after for each head, what you measured, and exactly what you would need to go on."
  end

  defp instruction(_unmoved) do
    "Measure why the figure did not move before changing more, then change the approach to the same outcome and say so in the description with the evidence, or end blocked with the figures if the cause is not in what you can change or measure here."
  end

  # The heads, over this workload and the ones it was revised from, on which the aim was recorded
  # as not moved.
  defp unmoved_heads(%Workload{} = workload) do
    workload
    |> Workloads.chain()
    |> Enum.flat_map(&Map.values(&1.aims || %{}))
    |> Enum.count(&(&1["state"] == "did_not_move"))
  end
end
