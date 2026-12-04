defmodule ControlPlane.ReachTest do
  @moduledoc """
  What a run's agent may reach beyond its workspace is off for every repository, and is on only
  where a person listed the repository (ADR 0047): the workload says what was switched on, for
  runs that change code, and nothing for the rest.
  """

  use ControlPlane.DataCase

  import ControlPlane.Fixtures

  alias ControlPlane.{Reach, Workloads}

  @runtime Path.expand("../../config/runtime.exs", __DIR__)
  @repo "erinversfeldcodes/gazebolang"
  @other "erinversfeldcodes/hephaestium"

  setup do
    previous = Application.get_env(:control_plane, :reach)
    on_exit(fn -> restore(previous) end)
  end

  defp restore(nil), do: Application.delete_env(:control_plane, :reach)
  defp restore(value), do: Application.put_env(:control_plane, :reach, value)

  defp configure(settings), do: Application.put_env(:control_plane, :reach, settings)

  defp made(extra \\ %{}) do
    {:ok, record} = Workloads.create(Map.merge(workload(), extra))
    Workloads.get(record.id).workload
  end

  test "with nothing configured, a workload carries nothing of it" do
    refute Map.has_key?(made(), "reach")
  end

  test "a repository that is listed is told what was switched on for it, and no other is" do
    configure(subagents: [@repo], search: [@repo, @other], fetch_domains: ["hexdocs.pm"])

    assert made()["reach"] == %{
             "subagents" => true,
             "search" => true,
             "fetchDomains" => ["hexdocs.pm"]
           }
  end

  test "a repository that is on for search only has no subagents" do
    configure(subagents: [@other], search: [@repo], fetch_domains: [])

    assert made()["reach"] == %{"subagents" => false, "search" => true, "fetchDomains" => []}
  end

  test "hosts to fetch from belong to search, and without it there are none" do
    configure(subagents: [@repo], search: [], fetch_domains: ["hexdocs.pm"])

    assert made()["reach"] == %{"subagents" => true, "search" => false, "fetchDomains" => []}
  end

  test "a repository that is not listed is told nothing" do
    configure(subagents: [@other], search: [@other], fetch_domains: ["hexdocs.pm"])

    refute Map.has_key?(made(), "reach")
  end

  test "runs that only read are given nothing, whatever is switched on" do
    configure(subagents: [@repo], search: [@repo], fetch_domains: ["hexdocs.pm"])

    for extra <- [
          %{"review" => %{"lens" => "spec", "pullRequestNumber" => "9"}},
          %{"completeness" => %{"skillDocument" => "x"}},
          %{"gap" => %{"skillDocument" => "x"}}
        ] do
      refute Map.has_key?(made(extra), "reach"), inspect(extra)
    end
  end

  test "a revision is given it as an implementation is" do
    configure(subagents: [@repo], search: [], fetch_domains: [])

    assert %{"subagents" => true} =
             made(%{"revision" => %{"pullRequestNumber" => "9", "attempt" => 1}})["reach"]
  end

  describe "observations (ADR 0048)" do
    test "a repository is told the names listed for it, and none it was not listed for" do
      configure(observe: %{@repo => ["statements", "logs"], @other => ["page"]})

      assert made()["reach"] == %{
               "subagents" => false,
               "search" => false,
               "fetchDomains" => [],
               "observe" => ["statements", "logs"]
             }
    end

    test "a judgement of completeness is given them, and a review is not" do
      configure(observe: %{@repo => ["statements"]})

      assert %{"observe" => ["statements"]} =
               made(%{"completeness" => %{"skillDocument" => "x"}})["reach"]

      refute Map.has_key?(
               made(%{"review" => %{"lens" => "spec", "pullRequestNumber" => "9"}}),
               "reach"
             )
    end

    test "without observations the workload says nothing of them" do
      configure(subagents: [@repo])

      refute Map.has_key?(made()["reach"], "observe")
    end
  end

  describe "the settings" do
    defp reach_config(environment) do
      names = ["HEPH_SUBAGENTS", "HEPH_SEARCH", "HEPH_FETCH_DOMAINS", "HEPH_OBSERVE"]
      previous = for name <- names, do: {name, System.get_env(name)}

      try do
        for name <- names, do: System.delete_env(name)
        for {name, value} <- environment, do: System.put_env(name, value)

        @runtime
        |> Config.Reader.read!(env: :test, target: :host)
        |> get_in([:control_plane, :reach])
      after
        for {name, value} <- previous do
          if value, do: System.put_env(name, value), else: System.delete_env(name)
        end
      end
    end

    test "none set is none configured" do
      assert reach_config([]) == nil
    end

    test "observations are named for each repository, as owner/name=one+two" do
      config = reach_config([{"HEPH_OBSERVE", " a/b=statements+logs , c/d=page,,e/f="}])

      assert config[:observe] == %{"a/b" => ["statements", "logs"], "c/d" => ["page"]}
    end

    test "each is a list, with its spaces and its empty items taken out" do
      config =
        reach_config([
          {"HEPH_SUBAGENTS", " a/b , c/d,,"},
          {"HEPH_SEARCH", "a/b"},
          {"HEPH_FETCH_DOMAINS", "hexdocs.pm, docs.rs"}
        ])

      assert config[:subagents] == ["a/b", "c/d"]
      assert config[:search] == ["a/b"]
      assert config[:fetch_domains] == ["hexdocs.pm", "docs.rs"]
    end
  end
end
