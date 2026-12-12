import { useEffect, useRef, useState, type ReactNode } from "react";
import { LoaderCircle } from "lucide-react";
import {
  accountApi, accountStore, changeNoticeText, listenForAccount, overwrittenText, refusalText,
  useAccount,
} from "../lib/account-api";
import SignInView from "./SignInView";

/**
 * The window inside an Account (batch 6, Ticket 03): while macOS asks the
 * person about the Keychain it says what it waits for, signed out it shows
 * the sign-in, while this Mac's copy is first built it says so, and then it
 * is the app. It keeps the account store the views read, from the shell's
 * answer and its events.
 */
export default function AccountGate({ children }: { children: ReactNode }) {
  const { state } = useAccount();
  const [asked, setAsked] = useState(false);
  const appShown = useRef(false);

  useEffect(() => {
    let live = true;
    const refresh = () => accountApi.state()
      .then((next) => { if (live) accountStore.setState(next ?? null); })
      .catch(() => {})
      .finally(() => { if (live) setAsked(true); });
    const stop = listenForAccount((event) => {
      switch (event.kind) {
        case "opened":
          void refresh();
          break;
        case "status":
          accountStore.setStatus(event.status);
          break;
        case "refused":
          accountStore.notice(refusalText(event.command, event.message));
          break;
        case "overwritten":
          accountStore.notice(overwrittenText(event.count));
          accountStore.overwrittenChanged();
          break;
        case "notice": {
          const text = changeNoticeText(event.notice);
          if (text) accountStore.notice(text);
          break;
        }
        // The copy was built anew (a restore): every view reads everything
        // again. The first build happens behind the loading screen.
        case "rebuilt":
          if (appShown.current) accountStore.rebuilt();
          break;
        case "signedOut":
          void refresh();
          break;
      }
    });
    // Asked once the window listens: what changes after the answer is heard.
    void stop.catch(() => {}).then(refresh);
    return () => {
      live = false;
      void stop.then((unlisten) => unlisten());
    };
  }, []);

  if (!asked) return null;
  if (state?.opening) {
    return (
      <main className="sign-in">
        <div className="sign-in-card" role="status">
          <LoaderCircle className="spin" size={18} aria-hidden="true" />
          <p>Opening your Account…</p>
          <p className="settings-hint">
            If macOS asks to use your keychain, enter your Mac password and choose Always Allow.
            Tasknotes keeps its sign-in there.
          </p>
        </div>
      </main>
    );
  }
  if (state && !state.signedIn) return <SignInView canMove={state.canMove} />;
  if (state?.status?.loading && !appShown.current) {
    return (
      <main className="sign-in">
        <div className="sign-in-card" role="status">
          <LoaderCircle className="spin" size={18} aria-hidden="true" />
          <p>Getting your Tasks and Notes from your Account…</p>
        </div>
      </main>
    );
  }
  appShown.current = true;
  return children;
}
