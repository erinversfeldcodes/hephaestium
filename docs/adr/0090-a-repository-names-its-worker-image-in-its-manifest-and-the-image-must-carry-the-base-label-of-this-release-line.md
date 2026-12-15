# 0090. A repository names its worker image in its manifest, and the image must carry the base label of this release line

## Status

Accepted

## Context

The worker image for the first managed repository (`worker-image/gazebolang.Dockerfile`) was built in this repository because that was the quickest way to give a run a toolchain. A toolchain is a fact about one product: gazebolang's Rust version, gates, linker and C toolchain are read from gazebolang's own files, and a third managed repository would need a third Dockerfile here. Athenaeum's own rule puts a product's facts in the managed repository.

Athenaeum v0.38.0 added an optional `[worker]` table to the manifest with one required key, `image`: a registry-qualified OCI reference with a tag or an `@sha256:` digest. Whether such an image is built on a base this release accepts is the reader's check, not the schema's.

## Decision

- **The manifest field is `[worker] image`.** The name and shape are Athenaeum's, enforced by the schema the pinned `athenaeum` crate carries, so `heph manifest check` accepts it and refuses a bare name, an untagged reference, an empty value and any second key. The pin is raised from v0.36.0 to v0.38.0.
- **A run reads it after its checkout exists and before anything runs in a container.** The executor reads `.athenaeum/manifest.toml`; where `[worker].image` is present it is the image of that run's container and wins over the worker's `--container` image. Where it is absent the worker's image is used, as before.
- **The run says which and why.** The log says it in one line, and the run record has a `worker_image` message (additive, field 52: `image`, `source` as `manifest` or `worker`, `why`, `base_version`). A run that is not contained reads no image and says that a manifest naming one was not used.
- **The base carries a label.** `worker-image/Dockerfile` sets `dev.hephaestium.worker-base` to the release the base was built from (the `HEPHAESTIUM_VERSION` build argument). An image built `FROM` the base inherits the label.
- **The rule: the label's major and minor version must equal this release's.** Patch releases of one line are accepted. Before 1.0 the minor version is the one that may break what an image built on the base relies on, and the executor and its hook in the image already must be exactly one release (the command check), which is asked next and decides whether it runs. The label is the earlier and plainer refusal, and it says what to build `FROM`.
- **A repository's image that fails the rule is refused before the first command, and the run ends blocked.** The executor reads the label with `docker image inspect` (pulling the image first when it is not on the machine). An image with no label, a label that is not a version, a label of another line, or one that cannot be read ends the run `blocked` with a question for a person. The message names the image, the label name and what it carried, and the version line required. Nothing runs in the image.
- **The worker's own image is only warned about.** An image given with `--container` that lacks the label, carries another line or cannot be read is used, with a warning in the log and the record's `why`, so a worker set up before the label existed keeps working. The command check decides whether it can run.
- **Limits are the run's, whatever the image.** The limits (`--user`, `--cap-drop ALL`, `no-new-privileges`, the capped executable `/tmp`, the limited network and its proxy, the one mount, the hook) are built from the run's own spec; the image is one word of the command line, and the only part of the spec a manifest chooses. A manifest cannot name an image to turn a limit off: the schema refuses a reference with whitespace, so no flag can ride in it, and no manifest key reaches the limits.

## Consequences

- The gazebolang image can move to gazebolang, built `FROM` the base. Until it is published there, a worker with no manifest field falls back to its `--container` image, which is the one built here. `worker-image/gazebolang.Dockerfile`, its build step in `scripts/build-worker-image.sh`, its publish step in `.github/workflows/worker-images.yml` and its checks are removed after the repository's own image exists and the manifest names it.
- A release must set the label from the version it publishes; `scripts/test-worker-image.sh` checks that the base and the derived image carry it.
- A repository's image is the repository's to keep current: when this release's line moves, an image built on an older base is refused with a message that says so, and is rebuilt.
- Not decided here: what a repository's image may hold beyond the base. Nothing it holds can widen the limits, because the limits are not read from it.
