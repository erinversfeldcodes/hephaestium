defmodule ControlPlane.CompletenessVerdict do
  @moduledoc """
  What a completeness verdict says once the runtime has applied its own rule to it.

  The judge is asked to mark a requirement that depends on anything it could not read
  `cannot_judge`, and to say what was out of reach in `could_not_check`. A model follows that
  by luck: a judge that could not read GitHub has listed it as out of reach and still written
  `not_met` for requirements that rested on no evidence at all. A requirement nobody could
  check is not a requirement that is not met, so the rule is applied here, once, to the verdict
  as it is kept, whatever the model wrote:

    * a requirement written `not_met` that rests on no evidence, or on evidence the verdict
      itself lists as out of reach, is `cannot_judge`;
    * a verdict written `not_met` that lists anything out of reach, or holds a requirement that
      could not be judged, is `cannot_judge` as a whole, unless some requirement is `not_met`
      on evidence that was seen. Then it stays `not_met`, and its requirements say which were
      unmet and which were not checked.

  Nothing is hidden: what the model wrote is kept beside what the runtime reads, as
  `written_verdict` on the verdict and `written_status` on each requirement it changed. A
  verdict the rule does not change is returned as it was.
  """

  @doc "The verdict with the rule applied; the same map when nothing in it needs changing."
  @spec normalise(map()) :: map()
  def normalise(%{"requirements" => requirements} = verdict) when is_list(requirements) do
    notes = notes(verdict)
    read = Enum.map(requirements, &requirement(&1, notes))
    changed? = read != requirements

    unmet? = Enum.any?(read, &(is_map(&1) and &1["status"] == "not_met"))
    unchecked? = notes != [] or Enum.any?(read, &(is_map(&1) and &1["status"] == "cannot_judge"))

    written = verdict["verdict"]
    now = if written == "not_met" and unchecked? and not unmet?, do: "cannot_judge", else: written

    if changed? or now != written do
      verdict
      |> Map.put("requirements", read)
      |> Map.put("verdict", now)
      |> Map.put("written_verdict", written)
      |> goal(written, now)
    else
      verdict
    end
  end

  def normalise(verdict), do: verdict

  @doc """
  How many requirements are met, are not met on evidence, were not checked and are owed. A
  requirement that is none of these (a status the contract does not know) is counted in none.
  """
  @spec tally(map()) :: %{
          met: non_neg_integer(),
          not_met: non_neg_integer(),
          not_checked: non_neg_integer(),
          owed: non_neg_integer(),
          total: non_neg_integer()
        }
  def tally(verdict) do
    statuses = for %{"status" => status} <- List.wrap(verdict["requirements"]), do: status
    count = fn word -> Enum.count(statuses, &(&1 == word)) end

    %{
      met: count.("met"),
      not_met: count.("not_met"),
      not_checked: count.("cannot_judge"),
      owed: count.("owed"),
      total: length(List.wrap(verdict["requirements"]))
    }
  end

  @doc """
  The tally in words: "3 of 4 requirements met" where every requirement was checked, and
  "1 met, 3 not checked" (with "not met" and "owed" where there are any) where one was not.
  """
  @spec tally_words(map()) :: String.t()
  def tally_words(verdict) do
    %{met: met, not_met: not_met, not_checked: not_checked, owed: owed, total: total} =
      tally(verdict)

    if not_checked == 0 do
      "#{met} of #{total} #{if total == 1, do: "requirement", else: "requirements"} met"
    else
      [{met, "met"}, {not_met, "not met"}, {owed, "owed"}, {not_checked, "not checked"}]
      |> Enum.reject(fn {n, word} -> n == 0 and word != "met" end)
      |> Enum.map_join(", ", fn {n, word} -> "#{n} #{word}" end)
    end
  end

  # What the verdict lists as out of reach, as lines.
  defp notes(verdict) do
    for note <- List.wrap(verdict["could_not_check"]), is_binary(note), String.trim(note) != "" do
      note |> String.downcase() |> String.trim()
    end
  end

  defp requirement(%{"status" => "not_met"} = requirement, notes) do
    if checked?(requirement["evidence"], notes),
      do: requirement,
      else: Map.merge(requirement, %{"status" => "cannot_judge", "written_status" => "not_met"})
  end

  defp requirement(requirement, _notes), do: requirement

  # Evidence the judge saw: there is some, and the verdict does not list it as out of reach.
  # The place is `where`, or `detail` in a verdict kept with that older name.
  defp checked?(%{} = evidence, notes) do
    place = [evidence["where"], evidence["detail"]] |> Enum.find(&is_binary/1) || ""
    place = place |> String.downcase() |> String.trim()
    place != "" and not Enum.any?(notes, &reaches?(&1, place))
  end

  defp checked?(_evidence, _notes), do: false

  # A note and an evidence place name the same thing when one holds the other.
  defp reaches?(note, place) do
    String.length(place) >= 3 and String.length(note) >= 3 and
      (String.contains?(note, place) or String.contains?(place, note))
  end

  # A goal the judge called not achieved cannot be called so once the verdict says it could not be
  # judged.
  defp goal(verdict, "not_met", "cannot_judge") do
    case verdict["goal"] do
      %{"status" => "not_achieved"} = goal ->
        Map.put(
          verdict,
          "goal",
          Map.merge(goal, %{"status" => "cannot_judge", "written_status" => "not_achieved"})
        )

      _ ->
        verdict
    end
  end

  defp goal(verdict, _written, _now), do: verdict
end
