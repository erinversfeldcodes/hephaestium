defmodule ControlPlane.TextTest do
  @moduledoc "The words a sentence is made of: empty text is nothing, and a noun agrees with its number."

  use ExUnit.Case, async: true

  alias ControlPlane.Text

  test "text a record left empty is nothing, and any other text is as it is" do
    assert Text.blank("") == nil
    assert Text.blank(nil) == nil
    assert Text.blank("x") == "x"
    assert Text.blank(" ") == " "
  end

  test "a noun is plural unless there is exactly one, and zero is plural" do
    assert Text.plural(1, "ticket") == "ticket"
    assert Text.plural(0, "ticket") == "tickets"
    assert Text.plural(2, "ticket") == "tickets"
  end

  test "a pair of words is chosen the same way" do
    assert Text.plural(1, "workload has", "workloads have") == "workload has"
    assert Text.plural(0, "workload has", "workloads have") == "workloads have"
    assert Text.plural(3, "workload has", "workloads have") == "workloads have"
  end

  test "a count is the number and its noun" do
    assert Text.count(1, "finding") == "1 finding"
    assert Text.count(0, "finding") == "0 findings"
    assert Text.count(12, "finding") == "12 findings"
  end
end
