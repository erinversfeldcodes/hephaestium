import { useCallback, useEffect, useState } from "react";
import type { Client, Session } from "./api";
import { Link, NavigateContext } from "./Link";
import { labellingPath, outcomesPath, parseRoute, spendPath, type Route } from "./route";
import { BoardPage } from "./views/BoardPage";
import { FleetPage } from "./views/FleetPage";
import { HealthPage } from "./views/HealthPage";
import { LabellingPage } from "./views/LabellingPage";
import { OutcomesPage } from "./views/OutcomesPage";
import { QueuePage } from "./views/QueuePage";
import { RunPage } from "./views/RunPage";
import { SpendPage } from "./views/SpendPage";
import { TicketDetailPage } from "./views/TicketDetailPage";
import { WorkersPage } from "./views/WorkersPage";
import { useRemote, type Remote } from "./useRemote";

type State =
  | { readonly kind: "loading" }
  | { readonly kind: "signed-out" }
  | { readonly kind: "signed-in"; readonly session: Session }
  | { readonly kind: "unreachable" };

/** Who is looking: a read that has no one signed in is signed out, and a read that failed is a control plane that cannot be reached. */
function standing(read: Remote<Session | null>): State {
  if (read.kind === "loading") return { kind: "loading" };
  if (read.kind === "failed") return { kind: "unreachable" };
  return read.value === null ? { kind: "signed-out" } : { kind: "signed-in", session: read.value };
}

function currentRoute(): Route {
  return parseRoute(window.location.pathname, window.location.search);
}

export function App({ client }: { readonly client: Client }) {
  const session = useRemote(() => client.session(), [client]);
  const state = standing(session);
  const [route, setRoute] = useState<Route>(currentRoute);

  // The back and forward buttons change the address without the app asking.
  useEffect(() => {
    const onPop = () => setRoute(currentRoute());
    window.addEventListener("popstate", onPop);
    return () => window.removeEventListener("popstate", onPop);
  }, []);

  const navigate = useCallback((path: string) => {
    window.history.pushState({}, "", path);
    setRoute(currentRoute());
  }, []);

  return (
    <NavigateContext.Provider value={navigate}>
      <header>
        <h1>Hephaestium</h1>
        {state.kind === "signed-in" && (
          <nav aria-label="Pages">
            <Link to="/" current={route.page === "board" || route.page === "ticket" || route.page === "run"}>Board</Link> <Link to="/queue" current={route.page === "queue"}>Queue</Link> <Link to={spendPath(null)} current={route.page === "spend"}>Spend</Link>{" "}
            <Link to="/health" current={route.page === "health"}>Health</Link> <Link to="/fleet" current={route.page === "fleet"}>Fleet</Link> <Link to={outcomesPath("skill", null, null)} current={route.page === "outcomes"}>Outcomes</Link>{" "}
            <Link to="/workers" current={route.page === "workers"}>Workers</Link> <Link to={labellingPath(null)} current={route.page === "labelling"}>Labelling</Link>
          </nav>
        )}
        {state.kind === "signed-in" && (
          <p>
            <span>{state.session.login}</span> <a href="/auth/logout">Sign out</a>
          </p>
        )}
      </header>
      <main>
        {state.kind === "loading" && <p>Loading</p>}
        {state.kind === "signed-out" && <a href="/auth/login">Sign in with GitHub</a>}
        {state.kind === "unreachable" && (
          <p role="alert">The control plane could not be reached.</p>
        )}
        {state.kind === "signed-in" && <Page client={client} route={route} />}
      </main>
    </NavigateContext.Provider>
  );
}

function Page({ client, route }: { readonly client: Client; readonly route: Route }) {
  switch (route.page) {
    case "board":
      return <BoardPage client={client} />;
    case "queue":
      return <QueuePage client={client} />;
    case "run":
      return <RunPage client={client} id={route.id} />;
    case "ticket":
      return <TicketDetailPage client={client} repository={route.repository} number={route.number} />;
    case "spend":
      return <SpendPage client={client} repository={route.repository} />;
    case "workers":
      return <WorkersPage client={client} />;
    case "fleet":
      return <FleetPage client={client} slots={route.slots} />;
    case "health":
      return <HealthPage client={client} days={route.days} />;
    case "labelling":
      return <LabellingPage client={client} repository={route.repository} />;
    case "outcomes":
      return <OutcomesPage client={client} group={route.group} changeSize={route.changeSize} ticketSize={route.ticketSize} />;
    case "not-found":
      return <p>There is no such page.</p>;
  }
}
