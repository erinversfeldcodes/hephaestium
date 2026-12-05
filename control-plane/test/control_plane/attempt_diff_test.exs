defmodule ControlPlane.AttemptDiffTest do
  @moduledoc """
  Why two attempts differed: a read of the two runs' recorded inputs and outputs that lists what
  is different and, apart from it, what is the same. It says only what the records hold; a field
  neither run recorded is the same (nothing) and is not listed as a difference.
  """

  use ControlPlane.DataCase, async: false

  import Ecto.Query
  import ControlPlane.Fixtures

  alias ControlPlane.{AttemptDiff, Repo, Workload, Workloads}

  defp attempt(request, attrs) do
    id = Ecto.UUID.generate()
    {:ok, created} = workload(id) |> Map.merge(request) |> Workloads.create()

    Repo.update_all(from(w in Workload, where: w.id == ^created.id),
      set: [
        state: attrs[:state] || "completed",
        reason: attrs[:reason],
        record: attrs[:record] || %{}
      ]
    )

    created.id
  end

  defp changed(diff), do: Map.new(diff.differences, &{&1.field, &1})

  test "lists each recorded input and output that differs, and names those that do not" do
    first =
      attempt(%{}, %{
        state: "failed",
        reason: "a gate failed",
        record: %{
          "gates" => [%{"name" => "test", "result" => %{"outcome" => "failed"}}],
          "modelsAnswered" => ["claude-opus-4"],
          "ticketSha256" => "aaaa",
          "configurationSha256" => "cfg"
        }
      })

    second =
      attempt(
        %{
          "earlierAttempts" => [%{"ended" => "a failed gate: test", "why" => "2 tests failed"}]
        },
        %{
          state: "completed",
          record: %{
            "gates" => [%{"name" => "test", "result" => %{"outcome" => "passed"}}],
            "modelsAnswered" => ["claude-sonnet-4"],
            "ticketSha256" => "aaaa",
            "configurationSha256" => "cfg",
            "pullRequest" => %{"commit" => "abc1234def"}
          }
        }
      )

    {:ok, diff} = AttemptDiff.between("erinversfeldcodes/gazebolang", 12, first, second)
    differences = changed(diff)

    assert differences["state"].a == ["failed"]
    assert differences["state"].b == ["completed"]
    assert differences["reason"].a == ["a gate failed"]
    assert differences["gates"].a == ["test: failed"]
    assert differences["gates"].b == ["test: passed"]
    assert differences["models_answered"].a == ["claude-opus-4"]
    assert differences["models_answered"].b == ["claude-sonnet-4"]
    assert differences["earlier_attempts"].a == []
    assert differences["earlier_attempts"].b == ["a failed gate: test: 2 tests failed"]
    assert differences["pushed"].b == ["abc1234def"]

    # The ticket text and the configuration were the same, and that is said, not left out.
    refute Map.has_key?(differences, "ticket_text")
    refute Map.has_key?(differences, "configuration")
    assert "ticket_text" in Enum.map(diff.same, & &1.field)
    assert "configuration" in Enum.map(diff.same, & &1.field)
    assert diff.a.id == first and diff.b.id == second
  end

  test "the trigger of a revision is compared as it was recorded" do
    request = fn kind ->
      %{
        "revision" => %{
          "pullRequestNumber" => "7",
          "trigger" => %{"kind" => kind, "lens" => "elixir"}
        }
      }
    end

    a = attempt(request.("review_blocked"), %{})
    b = attempt(request.("gate_failed"), %{})

    {:ok, diff} = AttemptDiff.between("erinversfeldcodes/gazebolang", 12, a, b)
    assert changed(diff)["trigger"].a == ["review_blocked (elixir)"]
    assert changed(diff)["trigger"].b == ["gate_failed (elixir)"]
  end

  test "a long text is cut and says it was" do
    long = String.duplicate("x", 5_000)
    a = attempt(%{}, %{state: "failed", reason: long})
    b = attempt(%{}, %{state: "failed", reason: "short"})

    {:ok, diff} = AttemptDiff.between("erinversfeldcodes/gazebolang", 12, a, b)
    [shown] = changed(diff)["reason"].a
    assert String.length(shown) < 1_100
    assert shown =~ "cut"
  end

  test "two runs that are the same in everything recorded have no difference" do
    a = attempt(%{}, %{record: %{"modelsAnswered" => ["m"]}})
    b = attempt(%{}, %{record: %{"modelsAnswered" => ["m"]}})

    {:ok, diff} = AttemptDiff.between("erinversfeldcodes/gazebolang", 12, a, b)
    assert diff.differences == []
  end

  test "a run that is not one of this ticket's is not found, and so is one that does not exist" do
    a = attempt(%{}, %{})
    other = Ecto.UUID.generate()

    assert AttemptDiff.between("erinversfeldcodes/gazebolang", 12, a, other) == :not_found
    assert AttemptDiff.between("erinversfeldcodes/gazebolang", 99, a, a) == :not_found
    assert AttemptDiff.between("erinversfeldcodes/gazebolang", 12, "not-an-id", a) == :not_found
  end
end
