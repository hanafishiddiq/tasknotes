import { useLayoutEffect, useRef, type ReactNode } from "react";
import { useBackCloses } from "../lib/phone";

interface PhoneDialogProps {
  open: boolean;
  className: string;
  label: string;
  onClose: () => void;
  children: ReactNode;
}

/**
 * The phone's drawer and Task sheet: a modal dialog, so the page behind it
 * is inert and focus returns where it came from. Escape, Back, a tap outside
 * and its own button all close it through `onClose`; its owner decides.
 */
export default function PhoneDialog({ open, className, label, onClose, children }: PhoneDialogProps) {
  const dialog = useRef<HTMLDialogElement>(null);
  useBackCloses(open, onClose);
  useLayoutEffect(() => {
    const element = dialog.current;
    if (!element) return;
    if (open && !element.open) element.showModal();
    else if (!open && element.open) element.close();
  }, [open]);
  return (
    <dialog ref={dialog} className={className} aria-label={label}
      onCancel={(event) => {
        // The file picker inside sends its own.
        if (event.target !== event.currentTarget) return;
        event.preventDefault();
        onClose();
      }}
      // The browser may close it by itself on a second Escape: the owner hears of it too.
      onClose={(event) => { if (open && event.target === event.currentTarget) onClose(); }}
      onClick={(event) => { if (event.target === event.currentTarget) onClose(); }}>
      {children}
    </dialog>
  );
}
