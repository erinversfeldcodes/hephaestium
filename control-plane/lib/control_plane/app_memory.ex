defmodule ControlPlane.AppMemory do
  @moduledoc """
  Whose machine a failing check says ran out of memory.

  Two machines can fail under a check. The one that builds or runs the checks (a CI runner) is
  not the change's, and a person is asked about it. The one that runs the deployed app the suite
  is run against is the change's product: an app that cannot hold its own suite in memory is a
  defect of the solution, and it is revised for, with the memory report the check printed.

  The two are told apart by what the log says. Only the preview's own report step prints the
  sampler's counted account of a reboot (`N uptime reset(s)`), a heading for the preview's
  memory, and the lines the app machine's log gave for the kernel's out-of-memory kill; a
  runner's own kill or shutdown is printed outside that report. The job's name is the fallback
  where a log has only a bare line.
  """

  @runner_shutdown ~r/The runner has received a shutdown signal|The hosted runner lost communication with the server/
  @kernel_oom ~r/Out of memory: Killed process/
  @reboot ~r/The machine rebooted during this run/
  @counted_reboot ~r/The machine rebooted during this run\*{0,2} \(\d+ uptime reset/
  @heading ~r/### Preview `[^`]*` memory during/
  @machine_lines ~r/Out of memory lines in `flyctl logs/
  @previewish ~r/preview|deployed/i

  @type reading :: %{
          runner: [{String.t(), String.t()}],
          app: nil | %{report: String.t(), evidence: String.t()}
        }

  @doc """
  What a failing check's log says of the machines. `runner` is the explanations that blame the
  machine running the check, each with the line that gave it; `app` is set when the deployed app's
  machine rebooted or was killed, with the report the check printed.
  """
  @spec read(String.t(), String.t() | nil) :: reading()
  def read(log, job_name) do
    indexed = log |> String.split("\n") |> Enum.with_index()
    find = fn pattern -> Enum.find(indexed, fn {line, _} -> line =~ pattern end) end

    heading = find.(@heading)
    machine_lines = find.(@machine_lines)
    kernel = find.(@kernel_oom)
    bare_reboot = find.(@reboot)
    named? = String.match?(job_name || "", @previewish)

    # A kill is the app's when the check's own report quotes it from the app machine's log, and
    # a bare line is the app's only where the job is itself the preview's.
    in_report? =
      kernel != nil and machine_lines != nil and elem(kernel, 1) > elem(machine_lines, 1)

    app_reboot = find.(@counted_reboot) || if(named? and heading != nil, do: bare_reboot)
    app_kill = if in_report? or (named? and heading != nil), do: kernel
    app_line = app_reboot || app_kill

    runner =
      for {pattern, why, applies} <- [
            {@runner_shutdown, "the runner was shut down or lost", true},
            {@kernel_oom, "the machine ran out of memory and the kernel killed a process",
             app_kill == nil},
            {@reboot, "the machine rebooted during the run", app_reboot == nil}
          ],
          applies,
          {line, _} <- List.wrap(find.(pattern)) do
        {why, evidence(line)}
      end

    app =
      if runner == [] and app_line != nil,
        do: %{report: report(indexed, heading, app_line), evidence: evidence(elem(app_line, 0))}

    %{runner: runner, app: app}
  end

  defp evidence(line), do: line |> clean() |> String.trim() |> String.slice(0, 200)

  # The report the check printed: from its heading on, or, where there is no heading, the lines
  # around the one that told of the failure.
  defp report(indexed, heading, {_, at}) do
    from = if heading, do: elem(heading, 1), else: max(at - 5, 0)

    indexed
    |> Enum.drop(from)
    |> Enum.take(30)
    |> Enum.map_join("\n", fn {line, _} -> clean(line) end)
    |> String.trim()
    |> String.slice(0, 2_500)
  end

  defp clean(line),
    do:
      line
      |> String.replace(~r/\e\[[\d;]*m/, "")
      |> String.replace(~r/\A\S*\d{4}-\d\d-\d\dT[\d:.]+Z /, "")

  @doc "The peak figures of a memory report, in kB: `%{rss: _, hwm: _, avail: _}` for those it has."
  @spec figures(String.t() | nil) :: %{optional(:rss | :hwm | :avail) => non_neg_integer()}
  def figures(text) do
    for {key, label} <- [rss: "Peak VmRSS", hwm: "Peak VmHWM", avail: "Lowest MemAvailable"],
        [_, kb] <- [Regex.run(~r/#{label}: (\d+) kB/, to_string(text))],
        into: %{},
        do: {key, String.to_integer(kb)}
  end

  @doc "The words an excerpt for the deployed app's memory failure opens with."
  def marker, do: "The deployed app under test"

  @doc """
  Whether the figures now are lower than the ones before: the peak resident size is the figure the
  change moves. Figures that cannot be compared count as lowered, so a revision is not refused
  for want of a number.
  """
  @spec lowered?(map(), map()) :: boolean()
  def lowered?(%{rss: before}, %{rss: now}), do: now < before
  def lowered?(_before, _now), do: true
end
