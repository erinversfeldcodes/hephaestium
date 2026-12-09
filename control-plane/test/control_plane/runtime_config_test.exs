defmodule ControlPlane.RuntimeConfigTest do
  @moduledoc """
  How the database connection is chosen at start (#140). The control plane and its tests
  can connect through Postgres's Unix socket, which a script that stops every process with
  a TCP connection to port 5432 does not see.
  """

  use ExUnit.Case, async: false

  @runtime Path.expand("../../config/runtime.exs", __DIR__)

  # The configuration `config/runtime.exs` gives for the Repo with this environment.
  defp repo_config(environment) do
    names = ["HEPH_PG_SOCKET_DIR", "DATABASE_URL"]
    previous = for name <- names, do: {name, System.get_env(name)}

    try do
      for name <- names, do: System.delete_env(name)
      for {name, value} <- environment, do: System.put_env(name, value)

      config = Config.Reader.read!(@runtime, env: :test, target: :host)
      get_in(config, [:control_plane, ControlPlane.Repo]) || []
    after
      for {name, value} <- previous do
        if value, do: System.put_env(name, value), else: System.delete_env(name)
      end
    end
  end

  test "with a socket directory the Repo connects through it" do
    config = repo_config([{"HEPH_PG_SOCKET_DIR", "/tmp"}])

    assert config[:socket_dir] == "/tmp"
  end

  test "without one the Repo's configuration is as it was" do
    refute Keyword.has_key?(repo_config([]), :socket_dir)
  end

  test "an empty setting is no setting" do
    refute Keyword.has_key?(repo_config([{"HEPH_PG_SOCKET_DIR", ""}]), :socket_dir)
  end

  test "a connection URL is still honoured beside it" do
    config =
      repo_config([
        {"HEPH_PG_SOCKET_DIR", "/tmp"},
        {"DATABASE_URL", "ecto://u:p@localhost/hephaestium_test"}
      ])

    assert config[:socket_dir] == "/tmp"
    assert config[:url] == "ecto://u:p@localhost/hephaestium_test"
  end

  describe "the log level (#292)" do
    defp logging(env, environment) do
      names = ["HEPH_LOG_LEVEL", "DATABASE_URL"]
      previous = for name <- names, do: {name, System.get_env(name)}

      try do
        for name <- names, do: System.delete_env(name)
        System.put_env("DATABASE_URL", "ecto://u:p@localhost/x")
        for {name, value} <- environment, do: System.put_env(name, value)

        config = Config.Reader.read!(@runtime, env: env, target: :host)

        %{
          level: get_in(config, [:logger, :level]),
          query_log: get_in(config, [:control_plane, ControlPlane.Repo, :log])
        }
      after
        for {name, value} <- previous do
          if value, do: System.put_env(name, value), else: System.delete_env(name)
        end
      end
    end

    test "a release logs at info and does not log queries there" do
      result = logging(:prod, [])

      assert result.level == :info
      # Ecto logs a query at its `log` level; it is below info when it is debug.
      assert result.query_log == :debug
    end

    test "the variable changes a release's level" do
      assert logging(:prod, [{"HEPH_LOG_LEVEL", "debug"}]).level == :debug
      assert logging(:prod, [{"HEPH_LOG_LEVEL", "warning"}]).level == :warning
      assert logging(:prod, [{"HEPH_LOG_LEVEL", "error"}]).level == :error
    end

    test "an invalid level stops the start and names the variable" do
      error =
        assert_raise RuntimeError, fn -> logging(:prod, [{"HEPH_LOG_LEVEL", "loud"}]) end

      assert error.message =~ "HEPH_LOG_LEVEL must be debug, info, warning or error"
    end

    test "development and tests keep their level unless the variable is set" do
      for env <- [:dev, :test] do
        assert logging(env, []).level == nil
        assert logging(env, [{"HEPH_LOG_LEVEL", ""}]).level == nil
        assert logging(env, [{"HEPH_LOG_LEVEL", "warning"}]).level == :warning
      end
    end
  end

  describe "the review App" do
    defp review_app(environment) do
      names = ["HEPH_REVIEW_APP_ID", "HEPH_REVIEW_APP_KEY_FILE"]
      previous = for name <- names, do: {name, System.get_env(name)}

      try do
        for name <- names, do: System.delete_env(name)
        for {name, value} <- environment, do: System.put_env(name, value)

        config = Config.Reader.read!(@runtime, env: :test, target: :host)
        get_in(config, [:control_plane, :review_app])
      after
        for {name, value} <- previous do
          if value, do: System.put_env(name, value), else: System.delete_env(name)
        end
      end
    end

    test "its id and key file are read, and the file's path is made absolute" do
      assert review_app([
               {"HEPH_REVIEW_APP_ID", "5862313"},
               {"HEPH_REVIEW_APP_KEY_FILE", "~/.config/hephaestium/review-app.pem"}
             ]) == [
               app_id: "5862313",
               key_file: Path.join(System.user_home!(), ".config/hephaestium/review-app.pem")
             ]
    end

    test "with nothing set there is no review App" do
      assert review_app([]) == nil
    end

    test "an empty setting is no setting" do
      assert review_app([{"HEPH_REVIEW_APP_ID", " "}, {"HEPH_REVIEW_APP_KEY_FILE", ""}]) == nil
    end

    test "either one alone is kept, and the App is still not enabled by it" do
      assert review_app([{"HEPH_REVIEW_APP_ID", "5862313"}]) == [app_id: "5862313"]
    end
  end

  describe "how long a run that did not complete keeps its checkout" do
    defp keep_hours(value) do
      previous = System.get_env("HEPH_WORKSPACE_KEEP_HOURS")

      try do
        if value,
          do: System.put_env("HEPH_WORKSPACE_KEEP_HOURS", value),
          else: System.delete_env("HEPH_WORKSPACE_KEEP_HOURS")

        config = Config.Reader.read!(@runtime, env: :test, target: :host)

        get_in(config, [:control_plane, :runner])
        |> List.wrap()
        |> Keyword.get(:workspace_keep_hours)
      after
        if previous,
          do: System.put_env("HEPH_WORKSPACE_KEEP_HOURS", previous),
          else: System.delete_env("HEPH_WORKSPACE_KEEP_HOURS")
      end
    end

    test "is the whole number of hours that is set" do
      assert keep_hours("6") == 6
      assert keep_hours("0") == 0
    end

    test "is not set when nothing is" do
      assert keep_hours(nil) == nil
      assert keep_hours("") == nil
    end

    test "a value that is not a whole number of hours stops the start, naming the setting" do
      for bad <- ["soon", "-1", "1.5", "3h"] do
        error = assert_raise RuntimeError, fn -> keep_hours(bad) end
        assert error.message =~ "HEPH_WORKSPACE_KEEP_HOURS"
      end
    end
  end

  describe "the free space below which a run is not started" do
    defp min_free(value) do
      previous = System.get_env("HEPH_MIN_FREE_MB")

      try do
        if value,
          do: System.put_env("HEPH_MIN_FREE_MB", value),
          else: System.delete_env("HEPH_MIN_FREE_MB")

        config = Config.Reader.read!(@runtime, env: :test, target: :host)
        get_in(config, [:control_plane, :runner]) |> List.wrap() |> Keyword.get(:min_free_mb)
      after
        if previous,
          do: System.put_env("HEPH_MIN_FREE_MB", previous),
          else: System.delete_env("HEPH_MIN_FREE_MB")
      end
    end

    test "is the whole number of megabytes that is set, and 0 is a limit" do
      assert min_free("2048") == 2048
      assert min_free("0") == 0
    end

    test "is not set when nothing is" do
      assert min_free(nil) == nil
      assert min_free("") == nil
    end

    test "a value that is not a whole number of megabytes stops the start, naming the setting" do
      for bad <- ["lots", "-5", "1.5", "10GB"] do
        error = assert_raise RuntimeError, fn -> min_free(bad) end
        assert error.message =~ "HEPH_MIN_FREE_MB"
      end
    end
  end

  describe "how many rounds a run reads its change in before it pushes" do
    defp prepush_rounds(value) do
      previous = System.get_env("HEPH_PREPUSH_ROUNDS")

      try do
        if value,
          do: System.put_env("HEPH_PREPUSH_ROUNDS", value),
          else: System.delete_env("HEPH_PREPUSH_ROUNDS")

        config = Config.Reader.read!(@runtime, env: :test, target: :host)
        get_in(config, [:control_plane, :settle]) |> List.wrap() |> Keyword.get(:prepush_rounds)
      after
        if previous,
          do: System.put_env("HEPH_PREPUSH_ROUNDS", previous),
          else: System.delete_env("HEPH_PREPUSH_ROUNDS")
      end
    end

    test "is the whole number that is set, and 0 is a number" do
      assert prepush_rounds("3") == 3
      assert prepush_rounds("0") == 0
    end

    test "is not set when nothing is, and the default is the code's" do
      assert prepush_rounds(nil) == nil
      assert prepush_rounds("") == nil
    end

    test "a value that is not a whole number of rounds stops the start, naming the setting" do
      for bad <- ["many", "-1", "1.5", "2 rounds"] do
        error = assert_raise RuntimeError, fn -> prepush_rounds(bad) end
        assert error.message =~ "HEPH_PREPUSH_ROUNDS"
      end
    end
  end

  test "the repositories whose epics are delivered on an integration branch are a list" do
    previous = System.get_env("HEPH_INTEGRATION")
    System.put_env("HEPH_INTEGRATION", " a/b , c/d,,")

    try do
      config = Config.Reader.read!(@runtime, env: :test, target: :host)
      assert get_in(config, [:control_plane, :settle])[:integration] == ["a/b", "c/d"]
    after
      if previous,
        do: System.put_env("HEPH_INTEGRATION", previous),
        else: System.delete_env("HEPH_INTEGRATION")
    end
  end
end
