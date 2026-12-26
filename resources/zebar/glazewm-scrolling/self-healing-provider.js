/**
 * Keeps a Zebar provider working after errors that it can't recover from.
 *
 * Zebar's battery provider looks up the battery once, when it starts. If
 * Windows then gives the battery a new tag, every later read fails until
 * the provider is recreated.
 *
 * Kept free of DOM and Zebar APIs so it can be unit tested with Node.
 */

/** Time to wait after an error before recreating a provider, in ms. */
const RETRY_DELAY = 10_000;

/**
 * Creates a provider, and replaces it with a new one after each error.
 *
 * Providers are replaced rather than restarted, since Zebar's `restart`
 * fails for good if the provider's backend task has already exited (e.g.
 * because there was no battery when it started).
 *
 * @template T
 * @param {() => object} createProvider Creates the Zebar provider.
 * @param {(output: T | null) => void} onChange Called with each output, or
 * with `null` on error.
 * @param {(callback: () => void, delay: number) => void} [schedule] Timer
 * function, replaceable for tests.
 */
export function createSelfHealingProvider(
  createProvider,
  onChange,
  schedule = (callback, delay) => setTimeout(callback, delay),
) {
  function start() {
    const provider = createProvider();
    let isReplacing = false;

    provider.onOutput(output => {
      if (!isReplacing) onChange(output);
    });

    provider.onError(() => {
      // Providers keep emitting errors until they're stopped.
      if (isReplacing) return;
      isReplacing = true;

      onChange(null);
      schedule(() => replace(provider), RETRY_DELAY);
    });
  }

  async function replace(provider) {
    try {
      await provider.stop();
    } catch (err) {
      // Expected if the backend task has already exited, or if the bar on
      // another monitor has already stopped it.
      console.warn('Failed to stop provider:', err);
    }

    start();
  }

  start();
}
