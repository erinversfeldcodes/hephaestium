import { render, screen } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import { ExternalLink } from "./ExternalLink";

describe("a link to another site", () => {
  it("is opened without handing the other site this page or saying where the person came from", () => {
    render(<ExternalLink href="https://github.com/o/r/pull/1">PR #1</ExternalLink>);
    const rel = screen.getByRole("link", { name: "PR #1" }).getAttribute("rel")?.split(/\s+/);
    expect(rel).toEqual(expect.arrayContaining(["noopener", "noreferrer"]));
  });

  it("is plain text, with no link, where there is no address", () => {
    render(<ExternalLink href={null}>PR #1</ExternalLink>);
    expect(screen.queryByRole("link")).toBeNull();
    expect(screen.getByText("PR #1")).toBeInTheDocument();
  });
});
