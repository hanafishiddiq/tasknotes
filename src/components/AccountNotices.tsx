import { accountStore, useAccount } from "../lib/account-api";

/**
 * The Account's notices in the Task view's banner row: Offline, with the
 * changes waiting to be sent; what a change met (refused, overwritten, kept
 * in Removed, renamed); and data from before Accounts still waiting to
 * move. Nothing without an Account.
 */
export default function AccountNotices({ onOpenSettings }: { onOpenSettings: () => void }) {
  const { state, notices } = useAccount();
  if (!state?.signedIn) return null;
  return (
    <>
      {state.status?.offline && (
        <div role="status" aria-label="Offline" className="notice-banner">
          <span>
            Offline — your changes are sent when you're back.
            {state.status.pending > 0 && ` ${state.status.pending} waiting.`}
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
