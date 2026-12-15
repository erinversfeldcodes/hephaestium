import { useState, type FormEvent } from "react";
import type { Client, CleanupReport, DeviceToken, DiskReport, IssuedToken } from "../api";
import { gigabytes, size, when } from "../format";
import { Copyable } from "../Copyable";
import { TableScroll } from "../TableScroll";
import { Shown, useRemote } from "../useRemote";

const CONFIG_DIR = "~/.config/hephaestium";

// Where `heph worker` looks for a token when it is given none. It is never offered for a new
// token: a second token saved there would replace the first worker's.
export const DEFAULT_TOKEN_FILE = `${CONFIG_DIR}/worker-token`;

// The file a token is saved to: named after the token, so that one token never overwrites another.
export function tokenFile(name: string): string {
  const safe = name
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, "-")
    .replace(/^-+|-+$/g, "");
  return `${CONFIG_DIR}/worker-token-${safe === "" ? "device" : safe}`;
}

function shellQuote(text: string): string {
  return `'${text.replace(/'/g, `'\\''`)}'`;
}

/**
 * What a worker said last of its disk, in words: refusing claims under its floor with the figures,
 * claiming again with when it stopped refusing, or fine with the figures. A worker that has not
 * said anything has not reported.
 */
function diskWords(disk: DiskReport | null): string {
  if (disk === null) return "not reported";
  const figures = `${gigabytes(disk.freeBytes)} GB free, the floor is ${gigabytes(disk.floorBytes)} GB`;
  if (disk.refusing) return `Refusing claims: ${figures}${disk.refusingSince === null ? "" : `, since ${when(disk.refusingSince)}`}`;
  if (disk.clearedAt !== null) return `Claiming again: ${figures}; it refused from ${when(disk.refusingSince)} until ${when(disk.clearedAt)}`;
  return figures;
}

/**
 * What the worker's last clean-up of finished runs' workspaces did, in words, or that it has
 * reported none.
 */
function cleanupWords(cleanup: CleanupReport | null): string {
  if (cleanup === null) return "no cleanup reported";
  const workspaces = cleanup.removed === 1 ? "workspace" : "workspaces";
  return `Last cleanup: removed ${cleanup.removed} ${workspaces}, freed ${size(cleanup.freedBytes)}, at ${when(cleanup.at)}`;
}

/**
 * What the last clean-up says of a worker that is refusing claims, when it was made after the
 * refusal began: that it freed nothing, so the space is not in the workspaces of finished runs it
 * may remove, or that it freed some and the disk is still under the floor. Nothing is said of
 * what does fill the disk, which the worker does not report.
 */
function cleanupCause(disk: DiskReport | null, cleanup: CleanupReport | null): string | null {
  if (disk === null || cleanup === null || !disk.refusing || disk.refusingSince === null) return null;
  if (Date.parse(cleanup.at) < Date.parse(disk.refusingSince)) return null;
  if (cleanup.freedBytes === 0) {
    return "The worker cleans up but the cleanup freed nothing, so the space is not in the workspaces of finished runs that it may remove.";
  }
  return `The last cleanup freed ${size(cleanup.freedBytes)} and the disk is still under the floor.`;
}

export function WorkersPage({
  client,
  origin = window.location.origin,
}: {
  readonly client: Client;
  readonly origin?: string;
}) {
  const [version, setVersion] = useState(0);
  // The secret lives in this state only: a reload, or leaving the page, loses it for good.
  const [issued, setIssued] = useState<IssuedToken | null>(null);
  const [failure, setFailure] = useState<string | null>(null);
  const [name, setName] = useState("");
  const file = issued === null ? "" : tokenFile(issued.token.name);
  const tokens = useRemote(() => client.deviceTokens(), [client, version]);

  async function make(event: FormEvent) {
    event.preventDefault();
    setFailure(null);
    const result = await client.makeDeviceToken(name.trim());
    if (result.ok) {
      setIssued(result.value);
      setName("");
      setVersion((v) => v + 1);
    } else {
      setFailure(result.error);
    }
  }

  async function revoke(token: DeviceToken) {
    setFailure(null);
    const result = await client.revokeDeviceToken(token.id);
    if (!result.ok) setFailure(result.error);
    if (issued?.token.id === token.id) setIssued(null);
    setVersion((v) => v + 1);
  }

  return (
    <section aria-labelledby="workers-page-heading">
      <h2 id="workers-page-heading">Workers</h2>
      {failure !== null && <p role="alert">{failure}</p>}

      {issued !== null && (
        <section aria-labelledby="new-token-heading">
          <h3 id="new-token-heading">{`Device token "${issued.token.name}"`}</h3>
          <p>This is the only time the token is shown. Copy it now.</p>
          <Copyable label="Device token" text={issued.secret} />
          <p>{`Save it to ${file}, which only you can read:`}</p>
          <Copyable label="Save command" text={`umask 077; printf '%s' ${shellQuote(issued.secret)} > ${file}`} />
          <p>Then run the worker, naming that file:</p>
          <Copyable label="Command" text={`HEPH_WORKER_TOKEN_FILE=${file} heph worker --control-plane ${origin} --container IMAGE`} />
          <p>Replace IMAGE with the container image agents run in. A worker refuses agent work without one, unless it is started with --uncontained, which runs agents with no filesystem or network boundary.</p>
          <p>{`To use this token as this machine's only worker, you may instead save it as ${DEFAULT_TOKEN_FILE}, which heph worker reads when no file is named.`}</p>
          <button type="button" onClick={() => setIssued(null)}>
            I have saved it
          </button>
        </section>
      )}

      <form onSubmit={make}>
        <label>
          Name the worker, for example the machine it runs on
          <input value={name} maxLength={80} onChange={(event) => setName(event.target.value)} />
        </label>{" "}
        <button type="submit" disabled={name.trim() === ""} aria-describedby="make-reason">
          Make a device token
        </button>
        {name.trim() === "" && <span id="make-reason"> Type a name first: a token needs one.</span>}
      </form>

      <Shown state={tokens}>
        {(rows) =>
          rows.length === 0 ? (
            <p>You have no device tokens.</p>
          ) : (
            <TableScroll>
<table>
              <thead>
                <tr>
                  <th>Name</th>
                  <th>Created</th>
                  <th>Last connected</th>
                  <th>Connected now</th>
                  <th>Running</th>
                  <th>Disk</th>
                  <th>Cleanup</th>
                  <th />
                </tr>
              </thead>
              <tbody>
                {rows.map((row) => (
                  <tr key={row.id}>
                    <td>{row.name}</td>
                    <td>{when(row.createdAt)}</td>
                    <td>{when(row.lastSeenAt)}</td>
                    <td>{row.revokedAt !== null ? "revoked" : row.connected ? "yes" : "no"}</td>
                    <td>{row.revokedAt !== null ? "-" : `${row.running} of ${row.slots}`}</td>
                    <td data-refusing={row.disk?.refusing ? "yes" : undefined}>
                      {row.revokedAt !== null ? "-" : [diskWords(row.disk), cleanupCause(row.disk, row.cleanup)].filter(Boolean).join(". ")}
                    </td>
                    <td>{row.revokedAt !== null ? "-" : cleanupWords(row.cleanup)}</td>
                    <td>
                      {row.revokedAt === null && (
                        <button type="button" onClick={() => void revoke(row)}>
                          {`Revoke ${row.name}`}
                        </button>
                      )}
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
</TableScroll>
          )
        }
      </Shown>
    </section>
  );
}
