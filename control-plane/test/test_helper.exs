# A test tagged `:known_defect` states what is right about a defect that is found and not yet
# fixed, so it fails until the defect is fixed; `mix test --only known_defect` runs them.
ExUnit.start(exclude: [:known_defect])
Ecto.Adapters.SQL.Sandbox.mode(ControlPlane.Repo, :manual)
