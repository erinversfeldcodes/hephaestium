defmodule ControlPlane.AppMemoryTest do
  use ExUnit.Case, async: true

  alias ControlPlane.AppMemory

  @report """
  2026-12-12T01:55:19.2784Z ### Preview `web` memory during the E2E run
  2026-12-12T01:55:19.2806Z - Peak VmRSS: 413172 kB (403.5 MB)
  2026-12-12T01:55:19.2806Z - Peak VmHWM: 415552 kB (405.8 MB)
  2026-12-12T01:55:19.2807Z - Lowest MemAvailable: 3020 kB (2.9 MB)
  2026-12-12T01:55:19.2808Z - **The machine rebooted during this run** (0 uptime reset(s), 2 gap(s) over 20 s, samples ended 234 s before the suite did, 0 Out of memory line(s) in the logs).
  """

  test "the preview's counted reboot is the app's, whatever the job is called" do
    assert %{runner: [], app: %{report: report}} = AppMemory.read(@report, "e2e")
    assert report =~ "Peak VmRSS: 413172 kB"
  end

  test "the script the step echoes is not a report" do
    echoed =
      ~s|printf "- **The machine rebooted during this run** (%d uptime reset(s), %d gap(s))\\n"\n|

    assert %{app: nil, runner: [{_, _}]} = AppMemory.read(echoed, "E2E suite against preview")
  end

  test "a kernel kill outside any report is the runner's, even in a preview job" do
    log = "[ 99.1] Out of memory: Killed process 77 (rustc)\n"
    assert %{app: nil, runner: [{why, _}]} = AppMemory.read(log, "E2E suite against preview")
    assert why =~ "ran out of memory"
  end

  test "a runner shut down is the runner's even beside a preview report" do
    log = @report <> "The runner has received a shutdown signal.\n"
    assert %{app: nil, runner: [_ | _]} = AppMemory.read(log, "preview")
  end

  test "figures and whether they were lowered" do
    assert AppMemory.figures(@report) == %{rss: 413_172, hwm: 415_552, avail: 3020}
    assert AppMemory.lowered?(%{rss: 500}, %{rss: 400})
    refute AppMemory.lowered?(%{rss: 400}, %{rss: 400})
    assert AppMemory.lowered?(%{}, %{rss: 400})
  end
end
