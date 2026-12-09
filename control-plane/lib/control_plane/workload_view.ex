defmodule ControlPlane.WorkloadView do
  @moduledoc """
  What a workload says, read by name. A workload keeps the request it was made from
  (`workload`), the record the executor kept when it ended (`record`) and where it was made from
  (`provenance`), each a map of the contract's own shape, and any of them may be missing. A
  caller asks here for a thing by its name and never walks the maps, so the path to a thing is in
  one place and a missing map is read as an empty one.
  """

  alias ControlPlane.Workload

  @doc "The request the workload was made from, empty when there is none."
  @spec request(%Workload{}) :: map()
  def request(%Workload{workload: request}), do: request || %{}

  @doc "The record the executor kept, empty when it has kept none."
  @spec record(%Workload{}) :: map()
  def record(%Workload{record: record}), do: record || %{}

  @doc "Where the workload was made from, empty when it is not known."
  @spec provenance(%Workload{}) :: map()
  def provenance(%Workload{provenance: provenance}), do: provenance || %{}

  @doc "What the record kept of the pull request the run opened, or nothing where it kept none."
  @spec pull_request(%Workload{}) :: map() | nil
  def pull_request(%Workload{} = w), do: record(w)["pullRequest"]

  @doc "The address of the pull request the run opened, from its record."
  @spec pull_request_url(%Workload{}) :: String.t() | nil
  def pull_request_url(%Workload{} = w), do: get_in(record(w), ["pullRequest", "url"])

  @doc "The commit the run pushed to its pull request, from its record."
  @spec pull_request_commit(%Workload{}) :: String.t() | nil
  def pull_request_commit(%Workload{} = w), do: get_in(record(w), ["pullRequest", "commit"])

  @doc "The branch the run recorded when it opened its pull request, as it was kept."
  @spec pull_request_branch(%Workload{}) :: term()
  def pull_request_branch(%Workload{} = w), do: get_in(record(w), ["pullRequest", "headBranch"])

  @doc "The gates the run kept, each as the record wrote it; none when it kept none."
  @spec gates(%Workload{}) :: [map()]
  def gates(%Workload{} = w), do: get_in(record(w), ["gates"]) || []

  @doc "The number of the revision attempt the request is of, 0 for a first run."
  @spec attempt(%Workload{}) :: integer()
  def attempt(%Workload{} = w), do: get_in(request(w), ["revision", "attempt"]) || 0

  @doc "How many times the ticket had been started again when the request was made."
  @spec restart(%Workload{}) :: integer()
  def restart(%Workload{} = w), do: request(w)["restart"] || 0

  @doc "The lens a review is of."
  @spec lens(%Workload{}) :: String.t() | nil
  def lens(%Workload{} = w), do: get_in(request(w), ["review", "lens"])

  @doc "The title of the ticket, as it was when the request was made."
  @spec ticket_title(%Workload{}) :: String.t() | nil
  def ticket_title(%Workload{} = w), do: get_in(request(w), ["ticket", "title"])

  @doc "The address of the ticket."
  @spec ticket_url(%Workload{}) :: String.t() | nil
  def ticket_url(%Workload{} = w), do: get_in(request(w), ["ticket", "url"])

  @doc "The model the run was asked for."
  @spec model_asked(%Workload{}) :: String.t() | nil
  def model_asked(%Workload{} = w), do: get_in(request(w), ["runtime", "model"])

  @doc "What the approval of the ticket says: who gave it and when; empty when none was."
  @spec approval(%Workload{}) :: map()
  def approval(%Workload{} = w), do: request(w)["approval"] || %{}

  @doc "The login of the person who approved the ticket."
  @spec approved_by(%Workload{}) :: String.t() | nil
  def approved_by(%Workload{} = w), do: get_in(request(w), ["approval", "approvedBy"])

  @doc "The time the approval was given, as the request wrote it."
  @spec approved_at(%Workload{}) :: String.t() | nil
  def approved_at(%Workload{} = w), do: get_in(request(w), ["approval", "approvedAt"])

  @doc "The branch the change is made on and delivered to, `nil` when the request names none."
  @spec base_branch(%Workload{}) :: String.t() | nil
  def base_branch(%Workload{} = w), do: get_in(request(w), ["repository", "baseBranch"])

  @doc "The digest of the ticket's text that the run read."
  @spec ticket_sha256(%Workload{}) :: String.t() | nil
  def ticket_sha256(%Workload{} = w), do: record(w)["ticketSha256"]

  @doc "What set a completeness judgement going, as its request says."
  @spec completeness_trigger(%Workload{}) :: map() | nil
  def completeness_trigger(%Workload{} = w), do: get_in(request(w), ["completeness", "trigger"])

  @doc "What an earlier attempt at the judgement was refused for, as its request says."
  @spec completeness_refused(%Workload{}) :: String.t() | nil
  def completeness_refused(%Workload{} = w), do: get_in(request(w), ["completeness", "refused"])

  @doc "The verdict of the completeness judgement the record holds."
  @spec completeness_verdict(%Workload{}) :: String.t() | nil
  def completeness_verdict(%Workload{} = w), do: get_in(record(w), ["completeness", "verdict"])

  @doc "The verdict of the review the record holds."
  @spec review_verdict(%Workload{}) :: String.t() | nil
  def review_verdict(%Workload{} = w), do: get_in(record(w), ["review", "verdict"])

  @doc "The findings of the review the record holds, as it wrote them."
  @spec review_findings(%Workload{}) :: list()
  def review_findings(%Workload{} = w), do: List.wrap(get_in(record(w), ["review", "findings"]))

  @doc "The Athenaeum release the run's texts were read from."
  @spec athenaeum_ref(%Workload{}) :: String.t() | nil
  def athenaeum_ref(%Workload{} = w), do: provenance(w)["athenaeumRef"]
end
