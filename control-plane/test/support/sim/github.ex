defmodule ControlPlane.Sim.GitHub do
  @moduledoc """
  The stand-in code host and tracker of a simulation: one process that holds every pull request,
  the commits of the default branch and the tickets the control plane made, and answers the
  control plane's calls through `ControlPlane.Sim.CodeHost` and `ControlPlane.Sim.Tracker`.

  It can fail as GitHub does. Which call fails is decided from the seed and the number of the
  call, never from the clock, so a run repeats its failures:

    * `:bad_gateway`: a 502 before anything was done.
    * `:lost_response`: the pull request was made and the answer was lost (a 502 after the effect).
    * `:exists_race`: another caller made the pull request between the check and the make, so the
      answer is a 422 that one already exists.
    * `:slow`: the answer comes late.
    * `:killed`: the control plane's process that was making the call died after the pull request
      was made (only a process that said it may be killed is ever killed).

  What this proves is the control plane's logic against those shapes. It does not prove that
  GitHub answers that way: the shapes were read from the real one, and the real adapter's own
  handling (it looks for an open pull request before it makes one) is mirrored here, not run.
  """

  use Agent

  alias ControlPlane.{Change, Sim.Rng, Ticket}

  @repository "sim/repo"

  @doc "The one repository a simulation is about."
  def repository, do: @repository

  def start_link(opts) do
    seed = Keyword.fetch!(opts, :seed)
    rate = Keyword.get(opts, :fault_percent, 15)

    Agent.start_link(
      fn ->
        %{
          seed: seed,
          rate: rate,
          calls: %{},
          prs: %{},
          by_head: %{},
          merged_heads: MapSet.new(),
          next_pr: 1,
          main: [],
          next_sha: 1,
          tickets: [],
          next_ticket: 5000,
          faults: []
        }
      end,
      name: __MODULE__
    )
  end

  # --- what the control plane asks ------------------------------------------------------

  @doc false
  def call(op, args) do
    killable? = Process.get(:sim_killable, false)

    {reply, delay} =
      Agent.get_and_update(__MODULE__, fn state -> handle(op, args, state, killable?) end)

    if delay > 0, do: Process.sleep(delay)
    if reply == :kill_caller, do: Process.exit(self(), :kill), else: reply
  end

  defp handle(op, args, state, killable?) do
    n = Map.get(state.calls, op, 0) + 1
    state = %{state | calls: Map.put(state.calls, op, n)}
    fault = fault(state, op, n)
    fault = if fault == :killed and not killable?, do: :bad_gateway, else: fault

    state =
      if fault,
        do: %{state | faults: [%{op: op, n: n, kind: fault} | state.faults]},
        else: state

    run(op, args, fault, state)
  end

  defp fault(state, op, n) when op in [:open_change, :change, :recent_commits] do
    if Rng.chance?(state.seed, {:fault, op, n}, state.rate) do
      kinds =
        case op do
          :open_change ->
            [bad_gateway: 3, lost_response: 3, exists_race: 3, slow: 1, killed: 3]

          _ ->
            [bad_gateway: 3, slow: 1]
        end

      Rng.pick(state.seed, {:kind, op, n}, kinds)
    end
  end

  defp fault(_state, _op, _n), do: nil

  defp run(:open_change, [_repository, head, base, title, body], fault, state) do
    existing = Map.get(state.by_head, head)
    merged? = MapSet.member?(state.merged_heads, head)

    case {fault, existing} do
      {:bad_gateway, _} ->
        {{:error, "gh: Bad Gateway (HTTP 502)"}, 0} |> with_state(state)

      # The branch's change merged, so the branch has nothing the base lacks and no new change is
      # made for it: GitHub answers a 422, and the open one it looks for first is no longer there.
      {_, nil} when merged? ->
        {{:error, "gh: Validation Failed: No commits between #{base} and #{head} (HTTP 422)"}, 0}
        |> with_state(state)

      {:exists_race, nil} ->
        {_pr, state} = make_pr(state, head, base, title, body)

        {{:error, "gh: Validation Failed: A pull request already exists (HTTP 422)"}, 0}
        |> with_state(state)

      {:lost_response, nil} ->
        {_pr, state} = make_pr(state, head, base, title, body)
        {{:error, "gh: Bad Gateway (HTTP 502)"}, 0} |> with_state(state)

      {:killed, nil} ->
        {_pr, state} = make_pr(state, head, base, title, body)
        {:kill_caller, 0} |> with_state(state)

      {_, nil} ->
        {pr, state} = make_pr(state, head, base, title, body)
        {{:ok, %{url: url(pr.number), number: pr.number}}, delay(fault)} |> with_state(state)

      # An open pull request for the branch is the answer, as the real adapter finds it first.
      {_, number} ->
        {{:ok, %{url: url(number), number: number}}, delay(fault)} |> with_state(state)
    end
  end

  defp run(:change, [_repository, number], fault, state) do
    number = if is_binary(number), do: String.to_integer(number), else: number

    cond do
      fault == :bad_gateway ->
        {{:error, "gh: Bad Gateway (HTTP 502)"}, 0} |> with_state(state)

      pr = state.prs[number] ->
        change = %Change{
          number: number,
          url: url(number),
          state: if(pr.state == :open, do: :open, else: :closed),
          merged: pr.state == :merged,
          head_sha: "head#{number}",
          head_ref: pr.head,
          base_ref: pr.base
        }

        {{:ok, change}, delay(fault)} |> with_state(state)

      true ->
        {{:error, "gh: Not Found (HTTP 404)"}, 0} |> with_state(state)
    end
  end

  defp run(:checks, _args, _fault, state), do: {{:ok, []}, 0} |> with_state(state)

  defp run(:recent_commits, [_repository, _since], fault, state) do
    if fault == :bad_gateway do
      {{:error, "gh: Bad Gateway (HTTP 502)"}, 0} |> with_state(state)
    else
      commits =
        for c <- state.main,
            do: %{
              sha: c.sha,
              message: c.message,
              at: c.at,
              author: %{login: "a-person", bot: false},
              parents: c.parents
            }

      {{:ok, commits}, delay(fault)} |> with_state(state)
    end
  end

  defp run(:ensure_branch, _args, _fault, state), do: {{:ok, :exists}, 0} |> with_state(state)
  defp run(:comment_on_change, _args, _fault, state), do: {:ok, 0} |> with_state(state)
  defp run(:environment, _args, _fault, state), do: {{:ok, []}, 0} |> with_state(state)

  # --- the tracker ----------------------------------------------------------------------

  defp run(:create_ticket, [_project, title, body], _fault, state) do
    key = state.next_ticket
    made = %{key: key, title: title, body: body}

    state = %{state | next_ticket: key + 1, tickets: [made | state.tickets]}
    {{:ok, %Ticket{key: key, state: :open}}, 0} |> with_state(state)
  end

  defp run(:ticket, [_project, key], _fault, state),
    do: {{:ok, %Ticket{key: key, state: :open, labels: []}}, 0} |> with_state(state)

  defp run(:parent, _args, _fault, state), do: {{:ok, nil}, 0} |> with_state(state)

  defp run(op, _args, _fault, state)
       when op in [
              :approved_tickets,
              :tickets_labelled,
              :tickets_since,
              :ticket_history,
              :ticket_edits,
              :open_epics,
              :sub_tickets,
              :comments
            ],
       do: {{:ok, []}, 0} |> with_state(state)

  defp run(op, _args, _fault, state)
       when op in [
              :link_sub_ticket,
              :block_ticket,
              :ensure_labels,
              :add_label,
              :remove_label,
              :comment_on_ticket,
              :close_ticket,
              :comment_as,
              :add_label_as
            ],
       do: {:ok, 0} |> with_state(state)

  defp run(op, _args, _fault, state),
    do: {{:error, "the simulation does not stand in for #{op}"}, 0} |> with_state(state)

  defp with_state({reply, delay}, state), do: {{reply, delay}, state}

  defp delay(:slow), do: 20
  defp delay(_), do: 0

  defp url(number), do: "https://github.com/#{@repository}/pull/#{number}"

  defp make_pr(state, head, base, title, body) do
    number = state.next_pr
    pr = %{number: number, head: head, base: base, title: title, body: body, state: :open}

    {pr,
     %{
       state
       | next_pr: number + 1,
         prs: Map.put(state.prs, number, pr),
         by_head: Map.put(state.by_head, head, number)
     }}
  end

  # --- what a person does on the code host ----------------------------------------------

  @doc """
  A person merges an open pull request. A merge that `red?` turns the default branch red. Returns
  the commit it made, or `:not_open`.
  """
  @spec merge(integer(), boolean()) :: {:ok, map()} | :not_open
  def merge(number, red?) do
    Agent.get_and_update(__MODULE__, fn state ->
      case state.prs[number] do
        %{state: :open} = pr ->
          {commit, state} = commit(state, "#{pr.title} (##{number})", red?, number)
          prs = Map.put(state.prs, number, %{pr | state: :merged})
          by_head = Map.delete(state.by_head, pr.head)

          {{:ok, commit},
           %{
             state
             | prs: prs,
               by_head: by_head,
               merged_heads: MapSet.put(state.merged_heads, pr.head)
           }}

        _ ->
          {:not_open, state}
      end
    end)
  end

  @doc "A person reverts a commit of the default branch, by a commit that says so."
  @spec revert(String.t()) :: {:ok, map()} | :unknown
  def revert(sha) do
    Agent.get_and_update(__MODULE__, fn state ->
      case Enum.find(state.main, &(&1.sha == sha)) do
        nil ->
          {:unknown, state}

        reverted ->
          subject = reverted.message |> String.split("\n", parts: 2) |> hd()

          {commit, state} =
            commit(
              state,
              "Revert \"#{subject}\"\n\nThis reverts commit #{sha}.",
              false,
              nil,
              reverted: sha
            )

          {{:ok, commit}, state}
      end
    end)
  end

  defp commit(state, message, red?, pull_request, extra \\ []) do
    sha =
      state.next_sha |> Integer.to_string(16) |> String.pad_leading(40, "0") |> String.downcase()

    parents = state.main |> Enum.take(1) |> Enum.map(& &1.sha)

    commit =
      Map.merge(
        %{
          sha: sha,
          message: message,
          red: red?,
          pull_request: pull_request,
          parents: parents,
          at: DateTime.utc_now()
        },
        Map.new(extra)
      )

    {commit, %{state | next_sha: state.next_sha + 1, main: [commit | state.main]}}
  end

  # --- what the audit reads -------------------------------------------------------------

  @doc "Everything the stand-in holds that the audit needs, as it stands."
  @spec truth() :: map()
  def truth do
    Agent.get(__MODULE__, fn state ->
      %{
        prs: state.prs,
        main: Enum.reverse(state.main),
        tickets: Enum.reverse(state.tickets),
        faults: Enum.reverse(state.faults),
        calls: state.calls
      }
    end)
  end

  @doc "The open pull requests, by number."
  @spec open_numbers() :: [integer()]
  def open_numbers do
    Agent.get(__MODULE__, fn state ->
      for {number, %{state: :open}} <- state.prs, do: number
    end)
    |> Enum.sort()
  end
end

defmodule ControlPlane.Sim.CodeHost do
  @moduledoc "The simulation's code host: every operation is answered by `ControlPlane.Sim.GitHub`."
  @behaviour ControlPlane.CodeHost

  alias ControlPlane.Sim.GitHub

  @impl true
  def capabilities, do: MapSet.new()

  for {op, arity} <- ControlPlane.CodeHost.behaviour_info(:callbacks), op != :capabilities do
    args = Macro.generate_arguments(arity, __MODULE__)

    @impl true
    def unquote(op)(unquote_splicing(args)), do: GitHub.call(unquote(op), unquote(args))
  end
end

defmodule ControlPlane.Sim.Tracker do
  @moduledoc "The simulation's tracker: every operation is answered by `ControlPlane.Sim.GitHub`."
  @behaviour ControlPlane.Tracker

  alias ControlPlane.Sim.GitHub

  @impl true
  def capabilities, do: MapSet.new()

  for {op, arity} <- ControlPlane.Tracker.behaviour_info(:callbacks), op != :capabilities do
    args = Macro.generate_arguments(arity, __MODULE__)

    @impl true
    def unquote(op)(unquote_splicing(args)), do: GitHub.call(unquote(op), unquote(args))
  end
end
