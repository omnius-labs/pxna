import { expect, it, vi } from "vitest";

const { error } = vi.hoisted(() => ({ error: vi.fn(() => 1) }));
vi.mock("sonner", () => ({ toast: { error } }));

import { ERROR_TOAST, toastError } from "./notify";

it("keeps an error toast until it is closed, with a close button", () => {
    expect(ERROR_TOAST).toEqual({ duration: Number.POSITIVE_INFINITY, closeButton: true });
    toastError("Could not change.");
    expect(error).toHaveBeenLastCalledWith("Could not change.", ERROR_TOAST);
});

it("passes the other options on, and keeps the error toast's lifetime", () => {
    toastError("Some items could not be deleted.", { description: "This is not allowed.", toasterId: "viewer" });
    expect(error).toHaveBeenLastCalledWith("Some items could not be deleted.", {
        ...ERROR_TOAST,
        description: "This is not allowed.",
        toasterId: "viewer",
    });
});

it("is the only way the sources show an error toast", () => {
    const sources = import.meta.glob<string>(["../**/*.{ts,tsx}", "!../**/*.test.{ts,tsx}", "!./notify.ts"], {
        query: "?raw",
        import: "default",
        eager: true,
    });
    expect(Object.keys(sources).length).toBeGreaterThan(50);
    const direct = Object.entries(sources)
        .filter(([, text]) => /\btoast\.error\(/.test(text))
        .map(([path]) => path);
    expect(direct).toEqual([]);
});
