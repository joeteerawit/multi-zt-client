/** Waiting for conditions, never for a fixed time: a slow or busy Mac only takes longer. */

export const TIMEOUT_MS = Number(process.env.E2E_TIMEOUT_MS ?? 90_000);

const pause = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms));

/**
 * Calls `check` until it returns something other than `undefined`, `null` or `false`, and
 * returns that. Errors count as not yet. Fails after `timeout` with `what` and the last error.
 */
/** Waits for `promise`, failing after `timeout` with `what`. */
export async function within<T>(promise: Promise<T>, what: string, timeout = TIMEOUT_MS): Promise<T> {
  let timer: ReturnType<typeof setTimeout> | undefined;
  const late = new Promise<never>((_, reject) => {
    timer = setTimeout(() => reject(new Error(`timed out waiting for ${what}`)), timeout);
  });
  try {
    return await Promise.race([promise, late]);
  } finally {
    clearTimeout(timer);
  }
}

export async function until<T>(
  what: string,
  check: () => Promise<T | undefined | null | false> | T | undefined | null | false,
  timeout = TIMEOUT_MS,
): Promise<T> {
  const started = Date.now();
  const deadline = started + timeout;
  let last: unknown = null;
  for (;;) {
    try {
      const value = await check();
      if (value !== undefined && value !== null && value !== false) {
        // E2E_TRACE=1 names the slow waits, to see where a run spends its time.
        if (process.env.E2E_TRACE && Date.now() - started > 2000) {
          process.stderr.write(`e2e: waited ${Date.now() - started} ms for ${what}\n`);
        }
        return value;
      }
    } catch (error) {
      last = error;
      if (process.env.E2E_TRACE) process.stderr.write(`e2e: not yet ${what}: ${String(error)}\n`);
    }
    if (Date.now() > deadline) {
      const why = last instanceof Error ? `: ${last.message}` : "";
      throw new Error(`timed out waiting for ${what}${why}`);
    }
    await pause(100);
  }
}
