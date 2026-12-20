# Sessions follow Access, and an ended session waits for the person

Cloudflare Access sets the session lifetime; the app does not choose one. While the Organization's
session is valid, the app renews Connection tokens silently. When the session ends, the app sends a
notification and shows Sign In on that Organization, without opening a browser. It stops or holds
the Organization's cloudflared processes at that point, because cloudflared opens a browser by
itself when it has no usable organization token. The browser opens only when the person chooses
Sign In.

Tokens are files with mode `0600` in the app's own directory, and they are deleted on Sign Out.
They are not kept in the Keychain, because cloudflared reads tokens only from files.

## Constraints

- Renewing a Connection token without a browser needs an organization token. Tested with
  cloudflared 2026.10.4 against two organizations: it works.
- Access returns that token only when the approve page follows a fresh login. If the browser
  already has a session for the hostname, Access returns the literal text `not-available` instead.
- cloudflared stores that text as if it were a token and then never replaces it, so the app must
  detect it and delete the file before the next sign-in.
- cloudflared opens the sign-in page with `open <url>`, so it lands in the default browser's last
  used profile, which can be the wrong one for the Organization. How the app handles this is not
  decided yet.

## Considered Options

- **Let cloudflared re-authenticate on its own.** Rejected: it opens browser tabs at random moments,
  once per Connection.
- **Keychain storage, written out to a file for each start.** Rejected: the file must exist while
  cloudflared runs, so the Keychain would add a second copy without removing the first.
