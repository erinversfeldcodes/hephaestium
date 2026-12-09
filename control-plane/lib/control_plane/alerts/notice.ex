defmodule ControlPlane.Alerts.Notice do
  @moduledoc """
  Telling a person that an alert is true: a ticket, in the repository the budget notice uses,
  naming each alert and its runbook. It goes by the same route and the same record as a burnt
  budget (`ControlPlane.Notices.tell/5`); an alert's claim is `alert:<key>`.

  An alert is told once for each condition and **day**, counted from the start of 1970, so a
  condition that stays true is told again the next day and one that flaps within a day is not
  told twice. Where no repository is named nothing is evaluated for the purpose and nothing is
  raised.
  """

  alias ControlPlane.{Alerts, Notices}

  @day 86_400

  @doc "Raise a ticket for the alerts true at `now` that nobody has been told of today."
  @spec raise_true(DateTime.t()) :: Notices.result()
  def raise_true(now \\ DateTime.utc_now()),
    do: Notices.in_notice_repository(&raise_in(&1, now))

  defp raise_in(repository, now) do
    period = div(DateTime.to_unix(now, :second), @day)
    true_now = Enum.filter(Alerts.evaluate(now), &Alerts.told_here?(&1.key))

    Notices.tell(repository, period, true_now, "alert:", fn claimed ->
      {title(claimed), body(claimed)}
    end)
  end

  defp title([one]), do: "Alert: #{one.name}"
  defp title(many), do: "Alerts: " <> Enum.map_join(many, ", ", & &1.name)

  defp body(alerts) do
    sections =
      Enum.map(alerts, fn a ->
        """
        ### #{a.name}

        #{a.detail}.

        Runbook: `#{a.runbook}`
        """
        |> String.trim_trailing()
      end)

    """
    Hephaestium found #{length(alerts)} #{if length(alerts) == 1, do: "condition", else: "conditions"} that need a person.

    #{Enum.join(sections, "\n\n")}

    This is a notice and not work: nothing runs it until a person approves it. Each condition is told once a day while it stays true. The Health page of the dashboard lists what is true now.
    """
  end
end
