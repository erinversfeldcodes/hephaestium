defmodule ControlPlane.CutTest do
  use ExUnit.Case, async: true

  alias ControlPlane.{Cut, WorkloadKind}

  # "é" is two bytes and "€" three.
  test "neither end splits a character" do
    for bytes <- 0..8 do
      assert String.valid?(Cut.first("aé€b", bytes)), "first #{bytes}"
      assert String.valid?(Cut.last("aé€b", bytes)), "last #{bytes}"
      assert byte_size(Cut.first("aé€b", bytes)) <= bytes
      assert byte_size(Cut.last("aé€b", bytes)) <= bytes
    end

    assert Cut.first("aé€b", 5) == "aé"
    assert Cut.last("aé€b", 5) == "€b"
    assert Cut.first("short", 100) == "short"
  end

  test "a request with no field that names a kind is an implementation" do
    assert WorkloadKind.of(%{}) == "implementation"
    assert WorkloadKind.of(nil) == "implementation"

    assert for(field <- WorkloadKind.fields(), do: WorkloadKind.of(%{field => %{}})) ==
             WorkloadKind.fields()
  end
end
