defmodule ControlPlane.Api.ParamsTest do
  @moduledoc """
  A request parameter is read as what it is or refused; an out-of-range number, a number with
  anything after it and a missing value are each told apart from one that is fine.
  """

  use ExUnit.Case, async: true

  import Plug.Test

  alias ControlPlane.Api.Params

  describe "integer/2" do
    test "reads digits in the range, at both ends of it" do
      assert Params.integer("1", 1..90) == {:ok, 1}
      assert Params.integer("90", 1..90) == {:ok, 90}
      assert Params.integer("0", 0..5) == {:ok, 0}
    end

    test "refuses a number outside the range, by one" do
      assert Params.integer("0", 1..90) == :error
      assert Params.integer("91", 1..90) == :error
      assert Params.integer("-1", 0..5) == :error
    end

    test "refuses anything that is not only a whole number" do
      for text <- ["", "1.5", "7days", " 7", "7 ", "seven", "0x10"] do
        assert Params.integer(text, 0..100) == :error, inspect(text)
      end
    end

    test "refuses what is not text" do
      assert Params.integer(7, 1..90) == :error
      assert Params.integer(nil, 1..90) == :error
      assert Params.integer(["7"], 1..90) == :error
    end
  end

  describe "query_integer/4" do
    test "gives the default where the parameter is not given, whatever the range" do
      assert Params.query_integer(conn(:get, "/x"), "days", 28, 1..7) == {:ok, 28}
    end

    test "reads the parameter where it is given" do
      assert Params.query_integer(conn(:get, "/x?days=3"), "days", 28, 1..7) == {:ok, 3}
    end

    test "refuses a given parameter that is out of range or empty" do
      assert Params.query_integer(conn(:get, "/x?days=8"), "days", 28, 1..7) == :error
      assert Params.query_integer(conn(:get, "/x?days="), "days", 28, 1..7) == :error
    end
  end

  describe "query_text/2" do
    test "gives the text of the parameter" do
      assert Params.query_text(conn(:get, "/x?repository=a/b"), "repository") == "a/b"
    end

    test "gives nothing for a missing or an empty parameter" do
      assert Params.query_text(conn(:get, "/x"), "repository") == nil
      assert Params.query_text(conn(:get, "/x?repository="), "repository") == nil
    end

    test "gives nothing for a parameter given more than once as a list" do
      assert Params.query_text(conn(:get, "/x?repository[]=a"), "repository") == nil
    end
  end

  describe "one_of/2" do
    test "gives the value where it is allowed, and an error where it is not" do
      assert Params.one_of("skill", ~w(skill lens)) == {:ok, "skill"}
      assert Params.one_of("other", ~w(skill lens)) == :error
      assert Params.one_of(nil, ~w(skill lens)) == :error
    end
  end
end
