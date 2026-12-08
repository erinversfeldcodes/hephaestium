defmodule ControlPlane.Repository do
  @moduledoc """
  A GitHub repository as `owner/name`: the one reader of the text, so that what is accepted here is
  what every other reader of the project accepts. The strings it takes and refuses are listed in
  `cases/repository/`, which each language's tests read.
  """

  # Letters, digits and single hyphens, none at either end, 39 at most.
  @owner ~r/\A[A-Za-z0-9]+(?:-[A-Za-z0-9]+)*\z/
  # Letters, digits, "-", "_" and ".", 100 at most.
  @name ~r/\A[A-Za-z0-9._-]+\z/

  @doc "The owner and the name of a repository, or `:error` when the text is not one."
  @spec parse(term()) :: {:ok, {String.t(), String.t()}} | :error
  def parse(text) when is_binary(text) do
    case String.split(text, "/") do
      [owner, name] -> if owner?(owner) and name?(name), do: {:ok, {owner, name}}, else: :error
      _ -> :error
    end
  end

  def parse(_), do: :error

  @doc "Like `parse/1`, with what to say to the person when the text is not a repository."
  @spec fetch(term()) :: {:ok, {String.t(), String.t()}} | {:error, String.t()}
  def fetch(text) do
    with :error <- parse(text),
         do: {:error, "#{inspect(text)} is not a repository as owner/name"}
  end

  @doc "Whether the text is a repository as `owner/name`."
  @spec valid?(term()) :: boolean()
  def valid?(text), do: parse(text) != :error

  defp owner?(owner), do: byte_size(owner) <= 39 and Regex.match?(@owner, owner)

  defp name?(name) do
    byte_size(name) <= 100 and Regex.match?(@name, name) and name not in [".", ".."] and
      not String.ends_with?(String.downcase(name), ".git")
  end
end
