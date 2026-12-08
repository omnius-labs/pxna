// @vitest-environment jsdom
import i18next from "i18next";
import { act } from "react";
import { createRoot } from "react-dom/client";
import { expect, it, vi } from "vitest";
import { toastError } from "../../library/notify";
import { stubMatchMedia } from "../../testing/preferences";
import { Toaster } from "./sonner";

it("gives an error toast a close button named in the interface language", async () => {
    Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
    const restore = stubMatchMedia(false);
    await i18next.changeLanguage("ja");
    const host = document.createElement("div");
    document.body.append(host);
    const root = createRoot(host);
    try {
        await act(async () => root.render(<Toaster />));
        await act(async () => {
            toastError("変更できませんでした。");
        });
        // sonner draws a toast after a timer, so wait for it.
        await vi.waitFor(() =>
            expect(document.querySelector("[data-sonner-toast]")?.textContent).toContain("変更できませんでした。"),
        );
        expect(document.querySelector("[data-sonner-toast] [data-close-button]")?.getAttribute("aria-label")).toBe(
            "閉じる",
        );
    } finally {
        await act(async () => root.unmount());
        host.remove();
        restore();
    }
});
