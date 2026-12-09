# Google sign-in, a Sign-up Limit, and what the Operator may see

Status: accepted (2026-12-09, batch 6 design, owner decisions Q1, Q9, Q13); not built yet.

Tasknotes online holds other people's data, not only the owner's. The owner wants anyone to be able to start easily, but not yet at an official launch.

## Decision

- **Google only.** People sign in with their own Google account through Tasknotes' own Google OAuth client (OpenID Connect, scopes `openid email profile`). There are no passwords and no other providers. Cloudflare Access is not used for sign-in, because it is built to admit a fixed list of people, not open sign-up.
- **Open sign-up with a Sign-up Limit (Q9).** Anyone may sign up until there are 10 Accounts. A Google sign-in beyond the limit creates no Account: it shows "Tasknotes is limited to 10 people for now" and puts the email on the Waitlist. The Operator can raise or remove the limit from Admin, so that later "everyone can sign in easily".
  - While no client can use an Account yet (Tickets 02 and 03), the limit stays at 1 so that only the Operator can sign up. The Operator raises it to 10 when the website ships (Ticket 04).
  - The Google consent screen must therefore be published "In production". In "Testing" mode only listed test users can sign in. Our scopes are non-sensitive, which should mean no Google review is needed; that has to be checked when the client is set up.
  - Google requires a home page and a privacy policy link on the consent screen.
- **Sessions.**
  - The website keeps an HTTP-only, Secure, SameSite cookie for a rolling 30 days.
  - A desktop app signs in by opening the system browser at the Worker's own sign-in page. After Google, the Worker hands a one-time code to the app's loopback address, and the app exchanges it for a device session, kept in the OS keychain. So one Google client (Web application) serves every client; Google's own loopback flow, which needs a separate Desktop-app client, is not used.
  - Signing out removes that device's Device Copy and session, never the Account's data or the pre-Account local database.
  - Each Account has a display name, from Google at first and editable in Settings; it is what others see in a Shared List.
- **Operator (Q13).** The Operator is the owner.
  - Admin shows each Account's email, sign-up date, last activity and usage, plus the Waitlist, and nothing of anyone's content. A short privacy page says so.
  - The Operator does not open other Accounts. A Durable Object's data is technically reachable by whoever controls the Cloudflare account, and the privacy page says that too.
- **Account Deletion (Q13).** An Account is erased permanently, including its Snapshots and images, when its owner asks the Operator. This is the one exception to "nothing is permanently deleted" (ADR 0002). Inside an Account nothing is purged.
  - Before erasing, the Operator's tool shows what will go, including Shared Lists Members would lose.
  - Self-service deletion waits for the official launch.
- **Quota.** 1 GB per Account by default (mostly images), adjustable per Account by the Operator. Writes that would pass it are refused with a plain message, and nothing already stored is touched.
- **Abuse.** Per-Account and per-address rate limits on sign-in, writes and AI requests, answered with 429, which every client shows as a refusal.

## Consequences

- **The Account becomes part of the rules.** The audit `interface` set grows (`web`), and each Audit Entry names its Account. No change to an existing core rule depends on who signed in, except Shared List roles (ADR 0019).
- **Real users.** A real user's data, the Google client and every deploy are production. Creating the Google client and publishing the consent screen are the owner's steps.
