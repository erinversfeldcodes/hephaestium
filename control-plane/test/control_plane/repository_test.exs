defmodule ControlPlane.RepositoryTest do
  use ExUnit.Case, async: true

  alias ControlPlane.Repository

  @cases Path.expand("../../../cases/repository", __DIR__)

  # The lines of a shared case file: comments and empty lines are skipped, the rest are read
  # exactly as they stand.
  defp cases(file) do
    lines =
      @cases
      |> Path.join(file)
      |> File.read!()
      |> String.split("\n")
      |> Enum.reject(&(&1 == "" or String.starts_with?(&1, "#")))

    assert length(lines) > 10, "#{file} lists too few cases to be the shared set"
    lines
  end

  test "every accepted string is a repository, split at its one slash" do
    for text <- cases("accepted.txt") do
      assert {:ok, {owner, name}} = Repository.parse(text), text
      assert owner <> "/" <> name == text
      assert Repository.valid?(text)
    end
  end

  test "every rejected string, and the empty one, is refused" do
    for text <- ["" | cases("rejected.txt")] do
      assert Repository.parse(text) == :error, inspect(text)
      refute Repository.valid?(text), inspect(text)
    end
  end

  test "a value that is not text is refused" do
    for value <- [nil, 1, :a, ["a/b"], {"a", "b"}] do
      assert Repository.parse(value) == :error
      refute Repository.valid?(value)
    end
  end
end
