defmodule ControlPlane.Clock do
  @moduledoc """
  The arithmetic of instants that the windows of the figures are made of: how long before an
  instant a window begins, and a stored time as an instant in UTC.
  """

  @doc "The instant `days` whole days before `time`."
  @spec days_ago(DateTime.t(), number()) :: DateTime.t()
  def days_ago(%DateTime{} = time, days), do: DateTime.add(time, -days * 86_400, :second)

  @doc "The instant `hours` whole hours before `time`."
  @spec hours_ago(DateTime.t(), number()) :: DateTime.t()
  def hours_ago(%DateTime{} = time, hours), do: DateTime.add(time, -hours * 3600, :second)

  @doc "A time the database gave, with or without its zone, as an instant in UTC."
  @spec utc(DateTime.t() | NaiveDateTime.t()) :: DateTime.t()
  def utc(%NaiveDateTime{} = time), do: DateTime.from_naive!(time, "Etc/UTC")
  def utc(%DateTime{} = time), do: time
end
