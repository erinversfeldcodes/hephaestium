defmodule ControlPlane.WorkloadKind.Query do
  @moduledoc """
  What a workload is for, asked of its request document inside a query. The same facts as
  `ControlPlane.WorkloadKind.of/1`, for the database to answer: each takes the request column of
  a workload (`w.workload`).
  """

  @doc "A review of a pull request."
  defmacro review?(request),
    do: quote(do: not is_nil(fragment("?->'review'", unquote(request))))

  @doc """
  A judgement made again on purpose to measure how often the judge repeats itself, which belongs
  to no ticket and no pull request. Takes a workload's `provenance`.
  """
  defmacro repeat?(provenance),
    do: quote(do: not is_nil(fragment("?->>'calibrationRepeatOf'", unquote(provenance))))

  @doc "A revision of a pull request."
  defmacro revision?(request),
    do: quote(do: not is_nil(fragment("?->'revision'", unquote(request))))

  @doc "A judgement of whether a ticket's goal is met."
  defmacro completeness?(request),
    do: quote(do: not is_nil(fragment("?->'completeness'", unquote(request))))

  @doc "A step in working out what a ticket is missing."
  defmacro gap?(request),
    do: quote(do: not is_nil(fragment("?->'gap'", unquote(request))))

  @doc "Work on a pull request that is already open: a review or a revision."
  defmacro on_pull_request?(request) do
    quote do
      not is_nil(fragment("?->'review'", unquote(request))) or
        not is_nil(fragment("?->'revision'", unquote(request)))
    end
  end

  @doc "A run that makes a change: an implementation or a revision, and not a judgement or a review."
  defmacro change_run?(request) do
    quote do
      is_nil(fragment("?->'review'", unquote(request))) and
        is_nil(fragment("?->'completeness'", unquote(request))) and
        is_nil(fragment("?->'gap'", unquote(request)))
    end
  end

  @doc """
  The number of the pull request a run's record names, which is a string of numerals where there
  is one, and nothing where there is none.
  """
  defmacro pr_number(record) do
    quote do
      fragment(
        "CASE WHEN ?->'pullRequest'->>'number' ~ '^[0-9]+$' THEN (?->'pullRequest'->>'number')::bigint END",
        unquote(record),
        unquote(record)
      )
    end
  end
end
