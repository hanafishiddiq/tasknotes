import { useEffect, useRef, useState, type ReactNode } from "react";
import { LoaderCircle } from "lucide-react";
import {
  accountApi, accountStore, changeNoticeText, listenForAccount, overwrittenText, refusalText,
  useAccount,
} from "../lib/account-api";
import { listenForQuit } from "../lib/quit";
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

  if (!asked) return <BeforeApp />;
  if (state?.opening) return <BeforeApp><Opening /></BeforeApp>;
  if (state && !state.signedIn) return <BeforeApp><SignInView canMove={state.canMove} /></BeforeApp>;
  if (state?.status?.loading && !appShown.current) {
    return <BeforeApp><Waiting>Getting your Tasks and Notes from your Account…</Waiting></BeforeApp>;
  }
  appShown.current = true;
  return children;
}

/**
 * What the window holds while the app is not in it. The app answers a quit
 * once its Notes are saved; here there is nothing to save, so quitting goes
 * ahead at once instead of waiting out the shell's timeout.
 */
function BeforeApp({ children }: { children?: ReactNode }) {
  useEffect(() => {
    const stop = listenForQuit(() => {});
    return () => void stop.then((unlisten) => unlisten());
  }, []);
  return children;
}

function Waiting({ children, hint }: { children: ReactNode; hint?: ReactNode }) {
  return (
    <main className="sign-in">
      <div className="sign-in-card" role="status">
        <LoaderCircle className="spin" size={18} aria-hidden="true" />
        <p>{children}</p>
        {hint && <p className="settings-hint">{hint}</p>}
      </div>
    </main>
  );
}

/** Opening takes a moment; only one that lasts is macOS asking the person. */
const KEYCHAIN_HINT_MS = 1500;

function Opening() {
  const [lasting, setLasting] = useState(false);
  useEffect(() => {
    const timer = setTimeout(() => setLasting(true), KEYCHAIN_HINT_MS);
    return () => clearTimeout(timer);
  }, []);
  return (
    <Waiting
      hint={lasting && "If macOS asks to use your keychain, enter your Mac password and choose "
        + "Always Allow. Tasknotes keeps its sign-in there."}
    >
      Opening your Account…
    </Waiting>
  );
}
