defmodule ControlPlane.AimTest do
  use ExUnit.Case, async: true

  alias ControlPlane.Aim

  @worked """
  Stop the preview running out of memory.

  ## Aim

  - Figure: the preview's peak resident memory (kB)
  - Direction: down
  - Read from: check `E2E suite against preview`
  - Pattern: `Peak VmRSS: (?<figure>[0-9.,]+) kB`
  - Margin: 5000

  ## Do

  Lower it.
  """

  defp aim(extra \\ []) do
    %{
      figure: "peak",
      direction: :down,
      source: {:check, "e2e"},
      pattern: "Peak VmRSS: (?<figure>[0-9.,]+) kB",
      margin: 0.0
    }
    |> Map.merge(Map.new(extra))
  end

  describe "parse" do
    test "a ticket with no aim has none, and nothing is made up" do
      assert Aim.parse("## Do\n\nChange it.\n\n## Done when\n\n- it works") == {:ok, nil}
      assert Aim.parse("") == {:ok, nil}
      assert Aim.parse(nil) == {:ok, nil}
    end

    test "the worked example: gazebolang's peak resident size line" do
      assert {:ok, parsed} = Aim.parse(@worked)
      assert parsed.direction == :down
      assert parsed.source == {:check, "E2E suite against preview"}
      assert parsed.margin == 5000.0
      assert parsed.figure == "the preview's peak resident memory (kB)"
      assert {:ok, 403_500.0} = Aim.read("x\nPeak VmRSS: 403500 kB (394 MB)\n", parsed)
    end

    test "a heading in a code fence is not the aim" do
      assert Aim.parse("```\n## Aim\nnonsense\n```\n") == {:ok, nil}
    end

    test "the directions" do
      for {text, expected} <- [
            {"up", :up},
            {"At most 400,000", {:at_most, 400_000.0}},
            {"at least 12.5", {:at_least, 12.5}}
          ] do
        assert {:ok, %{direction: ^expected}} =
                 Aim.parse(
                   "### aim:\nDirection: #{text}\nRead from: file `reports/size.txt`\nPattern: (?<figure>\\d+)\n"
                 )
      end
    end

    test "a malformed aim is refused, with what is wrong" do
      base = "- Read from: check `e2e`\n- Pattern: `(?<figure>\\d+)`\n- Direction: down\n"

      refusals = [
        {"## Aim\n- Direction: sideways\n- Read from: check `e2e`\n- Pattern: `(?<figure>1)`",
         "is not down, up"},
        {"## Aim\n- Direction: down\n- Pattern: `(?<figure>1)`", "does not say read from"},
        {"## Aim\n- Direction: down\n- Read from: check `e2e`", "does not say pattern"},
        {"## Aim\n" <> base <> "- Pattern: `(?<figure>2)`", "given twice"},
        {"## Aim\n" <> base <> "Just make it better.", "not one of"},
        {"## Aim\n- Direction: down\n- Read from: check `e2e`\n- Pattern: `(\\d+)`",
         "no capture named figure"},
        {"## Aim\n- Direction: down\n- Read from: check `e2e`\n- Pattern: `(?<figure>[`",
         "not a regular expression"},
        {"## Aim\n- Direction: at most lots\n- Read from: check `e2e`\n- Pattern: `(?<figure>1)`",
         "not a number"},
        {"## Aim\n" <> base <> "- Margin: -3", "below zero"},
        {"## Aim\n- Direction: down\n- Read from: file `../secret`\n- Pattern: `(?<figure>1)`",
         "inside the repository"},
        {"## Aim\n- Direction: down\n- Read from: somewhere\n- Pattern: `(?<figure>1)`",
         "is not `check"},
        {"## Aim\n" <> base <> "\n## Aim\n" <> base, "more than once"}
      ]

      for {text, why} <- refusals do
        assert {:error, message} = Aim.parse(text)
        assert message =~ why, "#{inspect(text)} was refused with #{inspect(message)}"
      end
    end
  end

  describe "read" do
    test "the last match is the figure, with a comma taken out" do
      assert {:ok, 2_000.0} = Aim.read("Peak VmRSS: 1 kB\nPeak VmRSS: 2,000 kB\n", aim())
    end

    test "text with no match, or no text, says so" do
      assert {:error, "nothing it printed matches the pattern"} = Aim.read("nothing", aim())
      assert {:error, _} = Aim.read(nil, aim())
    end

    test "a capture that is not a number is not a figure" do
      assert {:error, why} = Aim.read("v: abc", aim(pattern: "v: (?<figure>[a-z]+)"))
      assert why =~ "not a number"
    end

    test "other named captures do not displace the figure" do
      pattern = "(?<unit>kB) (?<figure>\\d+)"
      assert {:ok, 7.0} = Aim.read("kB 7", aim(pattern: pattern))
    end
  end

  describe "judge" do
    test "a figure that improves moved" do
      assert {:moved, text} = Aim.judge(aim(), {:ok, 399_000.0}, {:ok, 350_000.0})
      assert text =~ "399000 before, 350000 after"
    end

    test "an unchanged figure did not move" do
      assert {:did_not_move, text} = Aim.judge(aim(), {:ok, 399_000.0}, {:ok, 399_000.0})
      assert text =~ "The aim is not met"
    end

    test "a figure that moved the wrong way did not move" do
      assert {:did_not_move, _} = Aim.judge(aim(), {:ok, 399_000.0}, {:ok, 403_500.0})
      assert {:did_not_move, _} = Aim.judge(aim(direction: :up), {:ok, 5.0}, {:ok, 4.0})
      assert {:moved, _} = Aim.judge(aim(direction: :up), {:ok, 5.0}, {:ok, 6.0})
    end

    test "a change inside the margin did not move" do
      noisy = aim(margin: 10_000.0)
      assert {:did_not_move, _} = Aim.judge(noisy, {:ok, 405_000.0}, {:ok, 399_000.0})
      assert {:moved, _} = Aim.judge(noisy, {:ok, 405_000.0}, {:ok, 390_000.0})
    end

    test "a limit needs only the figure after" do
      most = aim(direction: {:at_most, 400_000.0})
      assert {:moved, _} = Aim.judge(most, {:error, "no base"}, {:ok, 390_000.0})
      assert {:did_not_move, _} = Aim.judge(most, {:error, "no base"}, {:ok, 403_500.0})
      assert {:moved, _} = Aim.judge(aim(direction: {:at_least, 5.0}), {:ok, 1.0}, {:ok, 5.0})
    end

    test "a figure that cannot be read is never a move" do
      assert {:unreadable, text} = Aim.judge(aim(), {:error, "there was no run"}, {:ok, 1.0})
      assert text =~ "before the change there was no run"
      assert {:unreadable, _} = Aim.judge(aim(), {:ok, 1.0}, {:error, "x"})
      assert {:unreadable, _} = Aim.judge(aim(), {:error, "x"}, {:error, "y"})

      assert {:unreadable, _} =
               Aim.judge(aim(direction: {:at_most, 1.0}), {:ok, 0.0}, {:error, "y"})
    end
  end
end
