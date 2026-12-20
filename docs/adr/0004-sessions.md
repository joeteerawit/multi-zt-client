# Sessions follow Access, and an ended session waits for the person

Cloudflare Access sets the session lifetime; the app does not choose one. While the Organization's
session is valid, the app renews Connection tokens silently. When the session ends, the app sends a
notification and shows Sign In on that Organization, without opening a browser. It stops the
Organization's cloudflared processes at that point, because cloudflared asks for a browser by
itself when it has no usable organization token. The browser opens only when the person chooses
Sign In.

Tokens are files with mode `0600` in the app's own directory, and they are deleted on Sign Out.
They are not kept in the Keychain, because cloudflared reads tokens only from files.

## Rules

- **Only a click opens the browser.** cloudflared runs with a `PATH` that has no `open`
  ([ADR 0001](0001-supervise-official-cloudflared.md)), so it can only print its sign-in link.
  During a Sign In the person clicked, the app reads the link, checks that it is `https` on the
  Connection's own hostname, and opens it once in the default browser. Any other time a link
  appears, the app stops that cloudflared instead.
- **At launch**, Connections that were on come back if the Organization still has a valid token.
  Otherwise it shows Sign In.
- **After a sign-in**, the Connections that were on come back. A new Organization turns on only
  its first Connection.
- **With an organization token**, one sign-in covers every Connection. **Without one** (Access
  gave the placeholder below), each Connection that asks for a browser needs its own Sign In,
  and the window says so; the Session lasts while any Connection token is valid.
- **The Session ends** when no valid token is left, or when the organization token stops working.
  cloudflared asks for a browser in the same way when Access refuses only one hostname, so while
  another Connection of the Organization runs, only the refused one stops and needs its own Sign In.
  The person gets one notification per end. The app shows when the Session ends.
- One sign-in at a time per Organization. It can be cancelled, and it gives up after five
  minutes.

## Constraints

- Renewing a Connection token without a browser needs an organization token. Tested with
  cloudflared 2026.10.4 against two organizations: it works.
- Access returns that token only when the approve page follows a fresh login. If the browser
  already has a session for the hostname, Access returns the literal text `not-available` instead.
- cloudflared stores that text as if it were a token and then never replaces it, so the app
  deletes the file before every sign-in.
- The sign-in page opens in the default browser, in its last used profile. Choosing a browser or
  a profile per Organization is not offered.

## Considered Options

- **Let cloudflared re-authenticate on its own.** Rejected: it opens browser tabs at random moments,
  once per Connection.
- **Keychain storage, written out to a file for each start.** Rejected: the file must exist while
  cloudflared runs, so the Keychain would add a second copy without removing the first.
