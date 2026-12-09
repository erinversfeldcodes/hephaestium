defmodule ControlPlane.ConfigTest do
  @moduledoc """
  A setting that is not set is read as what a caller says it is when it is not set: a missing
  group, a missing key and a key set to nothing are the same.
  """

  use ExUnit.Case, async: false

  alias ControlPlane.Config

  @group :config_test_group

  setup do
    previous = Application.fetch_env(:control_plane, :settle)

    on_exit(fn ->
      Application.delete_env(:control_plane, @group)

      case previous do
        {:ok, value} -> Application.put_env(:control_plane, :settle, value)
        :error -> Application.delete_env(:control_plane, :settle)
      end
    end)

    :ok
  end

  test "a group that is not set has no settings" do
    assert Config.group(@group) == []
    assert Config.get(@group, :anything) == nil
    assert Config.get(@group, :anything, 7) == 7
    assert Config.list(@group, :repositories) == []
  end

  test "a group set to nothing is the same as one not set" do
    Application.put_env(:control_plane, @group, nil)

    assert Config.group(@group) == []
    assert Config.get(@group, :anything, 7) == 7
  end

  test "a setting is what it was set to, and a setting set to nothing is not set" do
    Application.put_env(:control_plane, @group, count: 3, off: nil, names: ["a/b"])

    assert Config.get(@group, :count, 7) == 3
    assert Config.get(@group, :off, 7) == 7
    assert Config.get(@group, :missing, 7) == 7
    assert Config.list(@group, :names) == ["a/b"]
    assert Config.list(@group, :off) == []
  end

  describe "athenaeum_ref/0" do
    test "is the release the settle settings name" do
      Application.put_env(:control_plane, :settle, athenaeum_ref: "v0.34.0")
      assert Config.athenaeum_ref() == {:ok, "v0.34.0"}
    end

    test "is an error where none is named, or the name is empty or not text" do
      for settle <- [[], [athenaeum_ref: nil], [athenaeum_ref: ""], [athenaeum_ref: 34]] do
        Application.put_env(:control_plane, :settle, settle)
        assert Config.athenaeum_ref() == :error, inspect(settle)
      end
    end
  end
end
