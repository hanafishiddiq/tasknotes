# AI reaches an Account over the network with Agent Keys

Status: accepted (2026-12-09, batch 6 design, owner decision Q10); amends ADR 0004 and the v1 rule "no HTTP listener"; not built yet.

Today the CLI and the MCP stdio server open the local SQLite file after the person grants access (`ai_access`, a file beside the database). Once the record is an Account online (ADR 0015), an agent must reach it over the network. The owner also wants Claude on the phone to be able to use Tasknotes. Exposing an AI interface on the network is a change to the v1 invariant, and the owner approved it explicitly (Q10).

## Decision

- **Agent Keys.** An Account creates a named Agent Key in Settings for each agent, or for the CLI.
  - It is shown once, stored only as a hash, and revocable.
  - Settings shows each key's last use.
  - Every AI request names one, and the key is the grant: the `ai_access` file and the `access grant` step go away.
- **Remote MCP.** The Worker serves MCP at `https://tasknotes.adamaja.store/mcp` over streamable HTTP. It is stateless, so it suits Claude Code, claude.ai and the Claude app on a phone. Its tools, results and refusals stay the ones `tasknotes-mcp` offers today.
- **Local programs become thin clients.** `tasknotes-mcp` (stdio) and `tasknotes` (CLI) send the same requests to the Account with a key taken from the environment or from the system keychain. They keep no Device Copy (ADR 0016).
- **Exclude from AI.** The Account's Durable Object enforces it for every AI request, as the core does locally today (ADR 0004). Notes are never shared through a Shared List (ADR 0019), so a Member's agent cannot reach another Account's Notes at all.
- **Bulk Change.** An AI interface still only asks. The person approves or declines in any signed-in window of the Account, the website included. A Bulk Change names items of one database only; a request that spans an Account and a Shared List it does not own is refused and must be split. A request on a Shared List lives in the Owner's database and is approved by the Account whose agent asked, acting under its role there (ADR 0019).
- **Audit.** Every AI change records the Account, the interface (`cli`, `mcp`) and the Agent Key's name, so the history shows which agent did it.

## Consequences

- **The trust boundary moves.** ADR 0004's boundary moves from "official local interfaces" to "the Account online": a leaked key reads the Account until it is revoked. Keys are therefore never logged or exported, and are never put in a URL.
- **Permissions.** An Agent Key can do what its Account can do through AI interfaces, nothing more. Per-key permissions wait until someone needs them.
