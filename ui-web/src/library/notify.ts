import { type ExternalToast, toast } from "sonner";

/// The options of every toast that reports an error: it stays until the owner closes it, and has a close button (Web UI Design §5).
/// A notice of success keeps the library's default lifetime.
export const ERROR_TOAST: ExternalToast = { duration: Number.POSITIVE_INFINITY, closeButton: true };

/// Shows a toast that reports an error. Every error toast goes through it, so that none returns to the library's default lifetime.
export function toastError(message: string, options?: ExternalToast): string | number {
    return toast.error(message, { ...ERROR_TOAST, ...options });
}
