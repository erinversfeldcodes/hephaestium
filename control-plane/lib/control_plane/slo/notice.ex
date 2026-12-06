defmodule ControlPlane.Slo.Notice do
  @moduledoc """
  Telling a person that a budget is burnt: a ticket, in the repository a setting names, that says
  which budget, how far over, and what to look at. Where no repository is named nothing is
  raised, and nothing is read.

  A budget is told once for each **period**, a fixed stretch of the objectives' window length
  counted from the start of 1970, so that however often the job runs a person hears of a burnt
  budget once, and hears of it again only after a whole window in which to act. Each budget is
  claimed before the ticket is made, so two runs at once make one ticket; a ticket that could not
  be made gives the claims back, so the next run tries again. A ticket covers every budget that
  newly burnt, so one bad day is one notice and not five.
  """

  require Logger

  alias ControlPlane.{Slo, NoticeClaim, Tracker}

  @type result :: :off | :none | {:raised, String.t(), [String.t()]} | {:error, String.t()}

  @doc "Raise a notice for the budgets burnt in the window ending `now` that nobody has been told of."
  @spec raise_burnt(DateTime.t()) :: result()
  def raise_burnt(now \\ DateTime.utc_now()) do
    case Slo.notice_repository() do
      nil -> :off
      repository -> raise_in(repository, now)
    end
  end

  defp raise_in(repository, now) do
    days = Slo.objectives().window_days
    period = div(DateTime.to_unix(now, :second), 86_400 * days)
    report = Slo.report(DateTime.add(now, -days * 86_400, :second), now)

    tell(repository, period, Slo.burnt(report), "", fn claimed ->
      {title(claimed), body(claimed, report, repository)}
    end)
  end

  @doc """
  Tell a person of each of `items` (each has a `key`) once for the period: claim `prefix <> key`
  for each, make one ticket in the repository for those newly claimed, and give the claims back
  if it could not be made. The one route by which anything is raised, so a budget and an alert
  reach a person the same way and are never told twice.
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

  defp title([one]), do: "Budget burnt: #{one.name}"
  defp title(many), do: "Budgets burnt: " <> Enum.map_join(many, ", ", & &1.name)

  defp body(indicators, report, repository) do
    sections = Enum.map(indicators, &section(&1, repository))

    """
    Hephaestium measures runs and delivery against objectives. Over the #{report.window_days} days to #{DateTime.to_iso8601(report.to)}, #{length(indicators)} #{if length(indicators) == 1, do: "budget has", else: "budgets have"} been used up.

    #{Enum.join(sections, "\n\n")}

    The figures, the window and the sample behind each are on the Health page of the dashboard. This is a notice and not work: nothing runs it until a person approves it.
    """
  end

  defp section(i, repository) do
    {here, elsewhere} = Enum.split_with(i.tickets, &(&1.repository == repository))

    tickets =
      Enum.map(here, &"- ##{&1.number}: #{&1.why}") ++
        if elsewhere == [],
          do: [],
          else: [
            "- #{length(elsewhere)} #{if length(elsewhere) == 1, do: "ticket", else: "tickets"} in other repositories, which are not named here"
          ]

    looks = Enum.map(i.look_at, &"- #{&1}")

    """
    ### #{i.name}

    #{i.objective} Over #{i.sample} #{i.sample_unit} it was #{figure(i)}, and #{used(i.budget)}.

    What to look at:
    #{Enum.join(looks ++ tickets, "\n")}
    """
    |> String.trim_trailing()
  end

  defp figure(%{key: "spend", value: value}),
    do: "$#{:erlang.float_to_binary(value * 1.0, decimals: 2)} for each ticket"

  defp figure(%{value: value}), do: "#{Float.round(value * 100, 1)}%"

  defp used(%{unit: unit, used: used, allowed: allowed}),
    do: "the budget of #{trim(allowed)} #{unit} was used up: #{trim(used)} were spent"

  defp trim(number),
    do: number |> Kernel.*(1.0) |> Float.round(2) |> to_string() |> String.replace(~r/\.0$/, "")
end
