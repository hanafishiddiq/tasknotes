import { useState } from "react";
import { LoaderCircle } from "lucide-react";
import { accountApi, accountStore } from "../lib/account-api";
import { transport } from "../lib/transport";
import { errorMessage } from "../lib/error-message";

const { website } = transport.capabilities;

/**
 * Signed out: nothing to show but the way in. The browser does Google and
 * comes back to this Mac; the session is kept in the Keychain.
 */
export default function SignInView({ canMove }: { canMove: boolean }) {
  const [waiting, setWaiting] = useState(false);
  const [error, setError] = useState<string | null>(null);

  async function signIn() {
    setError(null);
    setWaiting(true);
    try {
      accountStore.setState(await accountApi.signIn());
    } catch (reason) {
      const message = errorMessage(reason);
      if (!/cancelled/i.test(message)) setError(message);
    } finally {
      setWaiting(false);
    }
  }

  return (
    <main className="sign-in">
      <section className="sign-in-card" aria-labelledby="sign-in-title">
        <h1 id="sign-in-title">Tasknotes</h1>
        <p>Sign in to see your Tasks and Notes {website ? "here, on your phone and in the Mac app" : "on this Mac, the website and your phone"}.</p>
        {canMove && (
          <p className="settings-hint">
            The Tasks and Notes already on this Mac stay here, untouched. After you sign in,
            Settings offers to move them into your Account.
          </p>
        )}
        {waiting ? (
          <div className="sign-in-waiting" role="status">
            <LoaderCircle className="spin" size={14} aria-hidden="true" />
            <span>Finish signing in in your browser…</span>
            <button type="button" className="button button-small" onClick={() => void accountApi.cancelSignIn()}>
              Cancel
            </button>
          </div>
        ) : (
          <button type="button" className="button button-primary" onClick={signIn}>
            Continue with Google
          </button>
        )}
        {!website && <p className="settings-hint">Your browser opens to sign in, then brings you back here.</p>}
        {error && <p className="settings-hint settings-hint--error" role="alert">{error}</p>}
      </section>
    </main>
  );
}
