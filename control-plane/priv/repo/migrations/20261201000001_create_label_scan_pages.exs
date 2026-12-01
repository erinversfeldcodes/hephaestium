defmodule ControlPlane.Repo.Migrations.CreateLabelScanPages do
  use Ecto.Migration

  # Which page of each pair of labels is read next, kept so that a restart does not send
  # every pair back to the first page and leave the later ones unread.
  def change do
    create table(:label_scan_pages, primary_key: false) do
      add :repository, :string, primary_key: true
      add :labels, :string, primary_key: true
      add :page, :integer, null: false
    end
  end
end
