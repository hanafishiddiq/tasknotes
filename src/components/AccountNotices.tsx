import { accountStore, useAccount } from "../lib/account-api";

/**
 * The Account's notices in the Task view's banner row: Offline, read only;
 * a change the Account refused (shown like a conflict); and data from
 * before Accounts still waiting to move. Nothing without an Account.
 */
export default function AccountNotices({ onOpenSettings }: { onOpenSettings: () => void }) {
  const { state, notices } = useAccount();
  if (!state?.signedIn) return null;
  return (
    <>
      {state.status?.offline && (
        <div role="status" aria-label="Offline, read only" className="notice-banner">
          <span>
            Offline, read only. Changes can be made again once Tasknotes is back online;
            Quick Capture and Pomodoro still work.
          </span>
        </div>
      )}
      {notices.map((notice) => (
        <div key={notice.id} role="alert" className="notice-banner">
          <span>{notice.text}</span>
          <button className="button button-small" type="button" onClick={() => accountStore.dismiss(notice.id)}>
            Dismiss
          </button>
        </div>
      ))}
      {state.canMove && (
        <div role="status" aria-label="Data on this Mac" className="notice-banner">
          <span>Your Tasks and Notes from before Accounts are still on this Mac.</span>
          <button className="button button-small" type="button" onClick={onOpenSettings}>
            Move them in Settings
          </button>
        </div>
      )}
    </>
  );
}
