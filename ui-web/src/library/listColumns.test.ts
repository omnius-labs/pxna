// @vitest-environment jsdom
import { beforeEach, expect, it, vi } from "vitest";

import {
    LIST_COLUMN_WIDTHS,
    LIST_COLUMNS_KEY,
    listGridColumns,
    nextColumnWidth,
    readColumnWidths,
    writeColumnWidths,
} from "./listColumns";

beforeEach(() => window.localStorage.clear());

const initial = { name: 360, place: 240, modified_at: 150, size: 84, kind: 80 };

it("starts every column at its initial width, and keeps a saved one within its range", () => {
    expect(readColumnWidths()).toEqual(initial);
    window.localStorage.setItem(LIST_COLUMNS_KEY, JSON.stringify({ name: 9999, size: 10, kind: 99.6, place: "wide" }));
    expect(readColumnWidths()).toEqual({
        ...initial,
        name: LIST_COLUMN_WIDTHS.name.max,
        size: LIST_COLUMN_WIDTHS.size.min,
        kind: 100,
    });
    window.localStorage.setItem(LIST_COLUMNS_KEY, "not json");
    expect(readColumnWidths()).toEqual(initial);
    window.localStorage.setItem(LIST_COLUMNS_KEY, "[300]");
    expect(readColumnWidths()).toEqual(initial);
});

it("lets the name and the location shrink to fit the listing, and keeps the other columns at their widths", () => {
    expect(listGridColumns(initial, false)).toBe("48px minmax(0, 360px) 150px 84px 80px");
    expect(listGridColumns({ ...initial, name: 200 }, true)).toBe(
        "48px minmax(0, 200px) minmax(0, 240px) 150px 84px 80px",
    );
});

it("does not throw when the widths cannot be saved or read", () => {
    vi.spyOn(Storage.prototype, "setItem").mockImplementation(() => {
        throw new Error("quota");
    });
    expect(() => writeColumnWidths(initial)).not.toThrow();
    vi.spyOn(Storage.prototype, "getItem").mockImplementation(() => {
        throw new Error("denied");
    });
    expect(readColumnWidths()).toEqual(initial);
    vi.restoreAllMocks();
});

it("starts an operation from the width a column shows, narrows no lower than its minimum, and widens without lowering the saved width", () => {
    // Not shrunk: the width shown is the saved one.
    expect(nextColumnWidth("name", 320, 360, 360)).toBe(320);
    expect(nextColumnWidth("name", 400, 360, 360)).toBe(400);
    expect(nextColumnWidth("name", 100, 360, 360)).toBe(LIST_COLUMN_WIDTHS.name.min);
    expect(nextColumnWidth("name", 2000, 360, 360)).toBe(LIST_COLUMN_WIDTHS.name.max);
    // Shrunk to 300 px from 900 px: narrowing goes from 300, and widening keeps 900.
    expect(nextColumnWidth("name", 284, 300, 900)).toBe(284);
    expect(nextColumnWidth("name", 316, 300, 900)).toBe(900);
    // Shrunk to 77 px, below the minimum: narrowing leaves the column as it is.
    expect(nextColumnWidth("name", 61, 77, 900)).toBe(900);
    expect(nextColumnWidth("name", 93, 77, 900)).toBe(900);
});
