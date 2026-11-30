defmodule ControlPlane.LogExcerptTest do
  use ExUnit.Case, async: true

  alias ControlPlane.LogExcerpt

  # A job's log as the code host gives it: every line stamped, and long enough to be cut.
  defp stamped(lines),
    do: Enum.map_join(lines, "\n", &("2026-11-27T10:00:00.0000000Z " <> &1))

  # Lines a passing test prints that read like failures.
  defp noise(count, what),
    do: for(n <- 1..count, do: "10:00:00.000 [error] #{what} #{n}: the request failed")

  test "an ExUnit report in the middle of a log full of words like error is in the excerpt" do
    log =
      stamped(
        noise(150, "a warning before") ++
          [
            "",
            "  1) test a person with write access answers (ControlPlane.ApiReplyTest)",
            "     test/control_plane/api_reply_test.exs:246",
            "     Assertion with == failed",
            "     code:  assert reply.status == 200",
            "     left:  403",
            "",
            "     right: 200",
            ""
          ] ++
          noise(300, "a database message after") ++
          ["983 tests, 1 failure"]
      )

    excerpt = LogExcerpt.cut(log, 8_000)

    assert excerpt =~ "1) test a person with write access answers"
    assert excerpt =~ "test/control_plane/api_reply_test.exs:246"
    assert excerpt =~ "right: 200", "the report goes on past a blank line inside it"
    assert excerpt =~ "983 tests, 1 failure"
    assert excerpt =~ "a database message after 300", "what is left is filled with other lines"
    assert byte_size(excerpt) <= 8_000
  end

  test "a Rust test's own output is kept before other matching lines" do
    log =
      stamped(
        [
          "failures:",
          "",
          "---- reset::reset_clears_the_form stdout ----",
          "thread 'reset' panicked at crates/web/src/reset.rs:40:5:",
          "assertion `left == right` failed",
          ""
        ] ++
          noise(400, "after") ++
          ["test result: FAILED. 12 passed; 1 failed; 0 ignored"]
      )

    excerpt = LogExcerpt.cut(log, 8_000)

    assert excerpt =~ "---- reset::reset_clears_the_form stdout ----"
    assert excerpt =~ "crates/web/src/reset.rs:40:5"
    assert excerpt =~ "test result: FAILED. 12 passed; 1 failed"
    assert byte_size(excerpt) <= 8_000
  end

  test "an Elm test's report is kept before other matching lines" do
    log =
      stamped(
        [
          "↓ BoardTest",
          "↓ groupOf",
          "✗ puts a cancelled run nowhere",
          "",
          "    \"flight\"",
          "    ╷",
          "    │ Expect.equal",
          ""
        ] ++
          noise(400, "after") ++
          ["TEST RUN FAILED", "Passed:   40", "Failed:   1"]
      )

    excerpt = LogExcerpt.cut(log, 8_000)

    assert excerpt =~ "✗ puts a cancelled run nowhere"
    assert excerpt =~ "Expect.equal"
    assert excerpt =~ "Failed:   1"
  end

  test "more reports than fit keep the first of them whole and the summary" do
    reports =
      for n <- 1..200 do
        [
          "  #{n}) test number #{n} (SomeTest)",
          "     test/some_test.exs:#{n}",
          "     " <> String.duplicate("x", 80),
          ""
        ]
      end

    excerpt =
      LogExcerpt.cut(stamped(List.flatten(reports) ++ ["500 tests, 200 failures"]), 3_000)

    assert excerpt =~ "1) test number 1 (SomeTest)"
    assert excerpt =~ "500 tests, 200 failures"
    refute excerpt =~ "200) test number 200"
    assert byte_size(excerpt) <= 3_000
  end

  test "a log with no report keeps the last matching lines, as before" do
    log = stamped(for(n <- 1..500, do: "setup #{n}") ++ ["FAILED: reset spec at reset.rs:40"])
    assert LogExcerpt.cut(log, 2_000) =~ "FAILED: reset spec at reset.rs:40"
  end

  test "a log that fits is quoted whole" do
    assert LogExcerpt.cut("one\ntwo\n", 8_000) == "one\ntwo"
  end
end
