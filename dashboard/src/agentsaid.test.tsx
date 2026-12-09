import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import { ApiError, type AgentText, type Client } from "./api";
import { AgentSaid } from "./AgentSaid";
import { fakeClient } from "./fixtures";

const said = (account: string): AgentText => ({ account, question: null, diagnosis: null, findings: [] });

describe("what the agent said of a run", () => {
  it("is read again from the keyboard, and shows the newer words with the focus kept on the control", async () => {
    const user = userEvent.setup();
    const agentText = vi.fn<Client["agentText"]>().mockResolvedValueOnce(said("first words")).mockResolvedValueOnce(said("later words"));
    render(<AgentSaid client={fakeClient({ agentText })} runId="w-1" />);

    await user.click(screen.getByRole("button", { name: "Read what the agent said" }));
    expect(await screen.findByText("first words")).toBeVisible();

    const again = screen.getByRole("button", { name: "Read again" });
    again.focus();
    await user.keyboard("{Enter}");
    expect(await screen.findByText("later words")).toBeVisible();
    expect(screen.queryByText("first words")).toBeNull();
    expect(agentText).toHaveBeenCalledTimes(2);
    expect(screen.getByRole("button", { name: "Read again" })).toHaveFocus();
  });

  it("offers to read again after a read that failed", async () => {
    const user = userEvent.setup();
    const agentText = vi.fn<Client["agentText"]>().mockRejectedValueOnce(new Error("down")).mockResolvedValueOnce(said("words"));
    render(<AgentSaid client={fakeClient({ agentText })} runId="w-1" />);

    await user.click(screen.getByRole("button", { name: "Read what the agent said" }));
    expect(await screen.findByRole("alert")).toHaveTextContent("could not be read");
    await user.click(screen.getByRole("button", { name: "Read again" }));
    expect(await screen.findByText("words")).toBeVisible();
  });

  it("says the session has ended, and offers the sign-in, when the read is refused as a person who is not signed in", async () => {
    const user = userEvent.setup();
    render(<AgentSaid client={fakeClient({ agentText: async () => Promise.reject(new ApiError(401, "no")) })} runId="w-1" />);

    await user.click(screen.getByRole("button", { name: "Read what the agent said" }));
    expect(await screen.findByText(/Your session has ended/)).toBeVisible();
    expect(screen.getByRole("link", { name: "Sign in with GitHub" })).toHaveAttribute("href", "/auth/login");
  });

  it("does not carry one run's words over to another run", async () => {
    const user = userEvent.setup();
    const client = fakeClient({ agentText: async (id) => said(`words of ${id}`) });
    const view = render(<AgentSaid key="w-1" client={client} runId="w-1" />);
    await user.click(screen.getByRole("button", { name: "Read what the agent said" }));
    expect(await screen.findByText("words of w-1")).toBeVisible();

    view.rerender(<AgentSaid key="w-2" client={client} runId="w-2" />);
    expect(screen.queryByText("words of w-1")).toBeNull();
    expect(screen.getByRole("button", { name: "Read what the agent said" })).toBeVisible();
  });
});
