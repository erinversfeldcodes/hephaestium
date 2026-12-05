defmodule ControlPlane.Trace.Exporter do
  @moduledoc """
  Where finished spans go. An exporter is given a batch of spans and the endpoint that is
  configured, and answers `:ok` or the reason it could not. The OTLP exporter sends them to a
  collector; a test's exporter keeps them.
  """

  @callback export(spans :: [map()], endpoint :: String.t()) :: :ok | {:error, String.t()}
end
