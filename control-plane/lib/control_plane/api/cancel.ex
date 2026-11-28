defmodule ControlPlane.Api.Cancel do
  @moduledoc """
  A person cancels a workload. It needs the session and a CSRF token like every write a person
  makes, and the reason the workload keeps names them.

  `200` with `{"state": "cancelled"}` when the workload was queued and ended at once; `202`
  with `{"state": "cancelling"}` when it is held and has been asked to stop (an executor is told
  through its lease, and the workload ends cancelled when the executor says so); `409` when it
  has ended already, or is claimed but has nothing running to stop; `404` when there is no such
  workload.
  """

  import Plug.Conn

  alias ControlPlane.{Leases, Workloads}

  def create(conn, %{"id" => id}, _settings, login) do
    with {:ok, id} <- Ecto.UUID.cast(id),
         %{} <- Workloads.get(id) do
      case Leases.cancel(id, login) do
        {:ok, :cancelled} ->
          json(conn, 200, %{state: "cancelled"})

        {:ok, :asked} ->
          json(conn, 202, %{state: "cancelling"})

        {:error, :unknown} ->
          json(conn, 404, %{error: "not found"})

        {:error, :finished} ->
          json(conn, 409, %{error: "the workload has ended already"})

        {:error, :not_running} ->
          json(conn, 409, %{error: "the workload has nothing running to stop"})
      end
    else
      _ -> json(conn, 404, %{error: "not found"})
    end
  end

  defp json(conn, status, body) do
    conn |> put_resp_content_type("application/json") |> send_resp(status, Jason.encode!(body))
  end
end
