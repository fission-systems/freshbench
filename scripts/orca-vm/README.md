# Orca per-workspace environments

`orca.yaml` defines four recipes. Each gives a workspace its own machine,
reached over SSH, with a clone of this repository at `/home/orca/freshbench`,
the toolchain CI uses, Claude Code, Gemini CLI, OpenCode and the `orca` CLI.

| Recipe | Where | Default shape | Cost |
| --- | --- | --- | --- |
| `docker-ssh` | container on this machine | 4 CPUs, 8 GB, x86-64 | free; shares this machine |
| `azure-vm-ssh` | Azure VM, `japanwest` | `Standard_B4s_v2` (4 vCPU, 16 GB, burstable) | billed |
| `gcp-vm-ssh` | Compute Engine VM, `asia-northeast3-a` | `e2-standard-4` (4 vCPU, 16 GB) | billed |
| `vultr-vm-ssh` | Vultr instance, `icn` | `vc2-4c-8gb` (4 vCPU, 8 GB) | billed |

A cloud machine bills while it exists. Suspending an Azure or Google VM stops
the compute charge but not the disk (or, on Azure, the public IP). Vultr bills
a halted instance like a running one, so only destroying it stops the charge.
Vultr's halt also cuts the power, so suspend first syncs and shuts the guest
down over SSH, and fails without halting a guest it cannot reach.

These environments are for development. They are not a measuring instrument:
do not publish numbers measured in one (`AGENTS.md`, hard invariants).

`scripts.setup` (`scripts/orca/setup.sh`) fetches crates and, if you have not
set a hooks path, enables `.githooks`. It does not build.

## One-time desktop setup

1. `jq` and `curl` on `PATH`.
2. Git push from an environment uses your forwarded ssh-agent; fetch needs no
   credential. Load a key that GitHub accepts (again after a reboot):

   ```bash
   ssh-add ~/.ssh/<your-github-key>
   ```

   A key used only for this can be revoked on its own. A GitHub SSH key reaches
   every repository your account can.
3. Orca reads agent forwarding from `~/.ssh/config`. Add:

   ```
   Host orca-freshbench-docker orca-freshbench-azure orca-freshbench-gcp orca-freshbench-vultr
     ForwardAgent yes
   ```

   Anything running in an environment, coding agents included, can use every key
   in your agent while the connection is open. Load only what it needs
   (`ssh-add -c` asks before each use). Leave out the aliases of providers you
   do not use.
4. Orca started from the Dock does not see your shell's exports. Put settings in
   `~/.config/orca-freshbench/env`, a shell file that the scripts source, and
   keep it `chmod 600`.

The scripts make `~/.config/orca-freshbench/id_ed25519` on first use. It is the
desktop's key for reaching environments, and its private half never leaves this
machine.

## Provider setup

| Provider | Needs |
| --- | --- |
| Docker | a running Docker (`orbctl start`) |
| Azure | `az login` |
| Google Cloud | `gcloud auth login`; `compute.googleapis.com` enabled; `FRESHBENCH_ENV_GCP_PROJECT` or a gcloud default project |
| Vultr | an API key with this machine's address on its allow list, as `VULTR_API_KEY` in `~/.config/orca-freshbench/env` or `api-key` in `~/.vultr-cli.yaml` |

Cloud firewalls let SSH in from this machine's current IPv4 address only. It is
looked up at `api.ipify.org`; set `FRESHBENCH_ENV_SSH_SOURCE_IP` to override.

## Images

Each provider needs its toolchain image once. It holds no credential.

```bash
scripts/orca-vm/image.sh <docker|azure|gcp|vultr> build
scripts/orca-vm/image.sh <provider> status
scripts/orca-vm/image.sh <provider> abort     # delete a half-done builder
```

The image clones `main` and builds the tests once, so a new environment only
rebuilds what changed. To keep it small, dev and test builds there carry line
tables only (`CARGO_PROFILE_DEV_DEBUG`); unset it for full debuginfo. Rebuild
the image to pick up a newer `main` or toolchain. The
toolchain pins are at the top of `provision.sh`; keep them in step with
`.github/workflows/test.yml`.

### Apple silicon: x86-64 or arm64

The Docker image is x86-64 by default, like CI and the cloud VMs, so on Apple
silicon it runs under emulation. `FRESHBENCH_ENV_PLATFORM=linux/arm64` builds
and runs a native image instead (its own tag). Measured on one M-series Mac:

| | `linux/amd64` (emulated) | `linux/arm64` (native) |
| --- | --- | --- |
| speed | 3-4 times slower | native |
| `cargo test -p freshbench` | one test fails, see below | passes |
| x86-64-only tests | run | 5 return early and count as passed |
| radare2 adapter end-to-end test | runs | skipped (no arm64 pin) |

Under emulation, spawning a program that does not exist succeeds and the child
exits 127 instead of the spawn failing, so
`pilot::tests::a_missing_zstd_is_an_error_that_names_the_program` fails. It
passes on real x86-64 (CI, the cloud VMs). Do not change the test for this.

## Signing the agents in

No script reads, copies or stores an agent credential.

**Docker.** Sign in once; every container mounts the Docker volume
`orca-freshbench-agent-auth`, so all workspaces share the login. Run these in
your own terminal:

```bash
scripts/orca-vm/agent-login.sh claude
scripts/orca-vm/agent-login.sh gemini     # "Sign in with Google", then /quit
scripts/orca-vm/agent-login.sh opencode
scripts/orca-vm/agent-login.sh status
```

The volume also holds the agents' settings and session history, and anything
running in one environment can read it. A shared volume is used rather than a
committed image because Claude Code's refresh token changes at each renewal: a
login baked into an image is signed out after the first environment renews it.

**Cloud VMs.** There is no shared volume. Sign in inside each new workspace:
`claude auth login`, `gemini`, `opencode auth login`.

`orca vm env doctor` checks Claude Code's sign-in. It only checks that Gemini
CLI and OpenCode are installed.

## Check

```bash
orca vm recipe doctor <recipe-id> --json               # static, free
orca vm recipe doctor <recipe-id> --provision --json   # creates and destroys one
orca vm env doctor --run-setup --json                  # inside the environment
```

Claude Code asks once in each new environment whether to trust the repository
folder. The recipes leave that answer to you.

The new-workspace composer lists recipes from the primary checkout's
`orca.yaml`, so a recipe on a branch does not appear there until it is merged.

## Settings

| Variable | Default | Meaning |
| --- | --- | --- |
| `FRESHBENCH_ENV_REF` | `main` | ref checked out in the environment's clone |
| `FRESHBENCH_ENV_CPUS`, `FRESHBENCH_ENV_MEMORY` | `4`, `8g` | container limits |
| `FRESHBENCH_ENV_PLATFORM` | `linux/amd64` | container platform |
| `FRESHBENCH_ENV_AZURE_LOCATION`, `FRESHBENCH_ENV_AZURE_SIZE` | `japanwest`, `Standard_B4s_v2` | VM shape |
| `FRESHBENCH_ENV_AZURE_SHUTDOWN_UTC` | `1700` | daily shutdown of every Azure VM |
| `FRESHBENCH_ENV_GCP_PROJECT` | gcloud default | project |
| `FRESHBENCH_ENV_GCP_ZONE`, `FRESHBENCH_ENV_GCP_MACHINE` | `asia-northeast3-a`, `e2-standard-4` | VM shape |
| `FRESHBENCH_ENV_GCP_MAX_RUN` | `12h` | the VM stops itself after this long |
| `FRESHBENCH_ENV_VULTR_REGION`, `FRESHBENCH_ENV_VULTR_PLAN` | `icn`, `vc2-4c-8gb` | instance shape |

Azure subscriptions cap vCPUs per region and limit the regions they may use.
Deallocated VMs still count against the cap, so a full region fails with a quota
error; pick another with `FRESHBENCH_ENV_AZURE_LOCATION`.

## Removing everything

Destroy the workspaces first; then delete the images and shared resources.

- Docker: `docker rmi orca-freshbench-base:amd64` (and `:arm64`), and
  `docker volume rm orca-freshbench-agent-auth` (signs the agents out)
- Azure: `az group delete -n orca-freshbench-images`
- Google Cloud: delete the image `orca-freshbench-base`, the firewall rule
  `orca-freshbench-ssh` and the network `orca-freshbench`
- Vultr: delete the snapshot and firewall group described `orca-freshbench*`
