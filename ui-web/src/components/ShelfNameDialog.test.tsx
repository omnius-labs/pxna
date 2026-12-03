// @vitest-environment jsdom
import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";

import { ShelfNameDialog, shelfNameError } from "./ShelfNameDialog";

const host = document.createElement("div");
const root = createRoot(host);

beforeEach(() => {
    Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
    document.body.append(host);
});
afterEach(async () => {
    await act(async () => root.render(null));
    host.remove();
});

const input = () => document.querySelector<HTMLInputElement>('[role=dialog] input[aria-label="Name"]')!;
const submit = () =>
    [...document.querySelectorAll<HTMLButtonElement>("[role=dialog] button")].find(
        (button) => button.textContent === "Save",
    )!;
const type = async (value: string) => {
    await act(async () => {
        Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(input(), value);
        input().dispatchEvent(new Event("input", { bubbles: true }));
    });
};

it("accepts 1 to 100 characters after surrounding whitespace is trimmed", () => {
    expect(shelfNameError("   ")).toBe("Enter a name.");
    expect(shelfNameError(" a ")).toBeUndefined();
    expect(shelfNameError("あ".repeat(100))).toBeUndefined();
    expect(shelfNameError(` ${"x".repeat(101)} `)).toBe("Use at most 100 characters.");
});

it("submits the trimmed name, stays open while it fails, and closes when it succeeds", async () => {
    const onSubmit = vi.fn().mockRejectedValueOnce(new Error("failed")).mockResolvedValueOnce(undefined);
    const onClose = vi.fn();
    await act(async () =>
        root.render(
            <ShelfNameDialog title="Name the Shelf" submitLabel="Save" onClose={onClose} onSubmit={onSubmit} />,
        ),
    );
    expect(submit().disabled).toBe(true);
    await type("  Cats  ");
    expect(submit().disabled).toBe(false);
    await act(async () => submit().click());
    expect(onSubmit).toHaveBeenLastCalledWith("Cats", "normal");
    expect(onClose).not.toHaveBeenCalled();
    await act(async () => submit().click());
    expect(onClose).toHaveBeenCalledTimes(1);
});

it("does not submit an unchanged name when renaming", async () => {
    await act(async () =>
        root.render(
            <ShelfNameDialog title="Rename" initial="Cats" submitLabel="Save" onClose={() => {}} onSubmit={vi.fn()} />,
        ),
    );
    expect(input().value).toBe("Cats");
    expect(submit().disabled).toBe(true);
    await type("Dogs");
    expect(submit().disabled).toBe(false);
});
