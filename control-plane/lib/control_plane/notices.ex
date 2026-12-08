defmodule ControlPlane.Notices do
  @moduledoc """
  Telling a person of something that needs them, by the one route every notice takes: a ticket,
  in the repository a setting names, made once for each subject and period. A burnt budget
  (`ControlPlane.Slo.Notice`) and a true alert (`ControlPlane.Alerts.Notice`) are told by it, so
  that they reach a person the same way and are never told twice.

  Each subject is claimed (`ControlPlane.NoticeClaim`) before the ticket is made, so two runs at
  once make one ticket; the claims of a ticket that could not be made are given back, so the next
  run tries again. Where no repository is named nothing is raised.
  """

  require Logger

  alias ControlPlane.{NoticeClaim, Slo, Tracker}

  @type result :: :off | :none | {:raised, String.t(), [String.t()]} | {:error, String.t()}

  @doc """
  Run `raise_in`, given the repository notices are told in, or say that notices are off where no
  repository is named.
  """
  @spec in_notice_repository((String.t() -> result())) :: result()
  def in_notice_repository(raise_in) do
    case Slo.notice_repository() do
      nil -> :off
      repository -> raise_in.(repository)
    end
  end

  @doc """
  Tell a person of each of `items` (each has a `key`) once for the period: claim `prefix <> key`
  for each, make one ticket in the repository for those newly claimed, and give the claims back
  if it could not be made. The one route by which anything is raised.
  """
  @spec tell(String.t(), integer(), [map()], String.t(), ([map()] -> {String.t(), String.t()})) ::
          result()
  def tell(repository, period, items, prefix, build) do
    case claim_all(items, prefix, period) do
      {:ok, []} -> :none
      {:ok, claimed} -> raise_claimed(repository, period, claimed, prefix, build)
      {:error, message} -> {:error, message}
    end
  end

  # Each claim is taken on its own, and those taken so far are given back if one cannot be: a
  # claim left without a ticket would silence the notice for the period.
  defp claim_all(items, prefix, period) do
    Enum.reduce_while(items, {:ok, []}, fn item, {:ok, claimed} ->
      try do
        if NoticeClaim.claim(prefix <> item.key, period),
          do: {:cont, {:ok, claimed ++ [item]}},
          else: {:cont, {:ok, claimed}}
      rescue
        exception ->
          for taken <- claimed, do: NoticeClaim.release(prefix <> taken.key, period)
          Logger.warning("could not claim a notice: #{Exception.message(exception)}")
          {:halt, {:error, Exception.message(exception)}}
      end
    end)
  end

  defp raise_claimed(repository, period, claimed, prefix, build) do
    keys = Enum.map(claimed, & &1.key)

    result =
      try do
        {title, body} = build.(claimed)
        make(repository, title, body)
      rescue
        # A body that cannot be built is a notice that could not be raised, like a ticket that
        # could not be made.
        exception -> {:error, Exception.message(exception)}
      end

    case result do
      {:ok, ticket} ->
        for key <- keys, do: NoticeClaim.raised(prefix <> key, period, to_string(ticket.key))
        {:raised, to_string(ticket.key), keys}

      {:error, message} ->
        for key <- keys, do: NoticeClaim.release(prefix <> key, period)
        Logger.warning("could not raise a notice: #{message}")
        {:error, message}
    end
  end

  # A raise is an answer too: a claim left behind would stop the budget ever being told.
  defp make(repository, title, body) do
    Tracker.create_ticket(repository, title, body)
  rescue
    exception -> {:error, Exception.message(exception)}
  end
end
