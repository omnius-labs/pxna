// @vitest-environment jsdom
import { beforeEach, expect, it, vi } from "vitest";

import { CONDITIONS_FOLDED_KEY, readConditionsFolded, writeConditionsFolded } from "./conditionsPanel";

beforeEach(() => window.localStorage.clear());

it("is unfolded until it is folded, and keeps the choice", () => {
    expect(readConditionsFolded()).toBe(false);
    writeConditionsFolded(true);
    expect(window.localStorage.getItem(CONDITIONS_FOLDED_KEY)).toBe("true");
    expect(readConditionsFolded()).toBe(true);
    writeConditionsFolded(false);
    expect(readConditionsFolded()).toBe(false);
});

it("does not throw when the storage cannot be used", () => {
    vi.spyOn(Storage.prototype, "setItem").mockImplementation(() => {
        throw new Error("quota");
    });
    vi.spyOn(Storage.prototype, "getItem").mockImplementation(() => {
        throw new Error("denied");
    });
    expect(() => writeConditionsFolded(true)).not.toThrow();
    expect(readConditionsFolded()).toBe(false);
    vi.restoreAllMocks();
});
