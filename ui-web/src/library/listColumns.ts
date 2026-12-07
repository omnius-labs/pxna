import { useCallback, useState } from "react";

import { clampWidth, type WidthRange } from "./panelWidth";
import type { SortPreference } from "./preferences";

/// The columns of a wide screen's list whose widths change: the sort keys and "場所" (Location).
export type ListColumn = SortPreference["key"] | "place";

/// The `localStorage` key of the widths of the list's columns, an object from column to CSS px.
export const LIST_COLUMNS_KEY = "pxna.listColumns";

/// The range of each column's width. The thumbnail's column does not change.
export const LIST_COLUMN_WIDTHS: Record<ListColumn, WidthRange> = {
    name: { min: 120, max: 1200, initial: 360 },
    place: { min: 80, max: 800, initial: 240 },
    modified_at: { min: 80, max: 320, initial: 150 },
    size: { min: 56, max: 200, initial: 84 },
    kind: { min: 56, max: 200, initial: 80 },
};

/// How much "幅を広げる" (Widen) and "幅を狭める" (Narrow) of a heading's context menu change a column's width, in CSS px.
export const LIST_COLUMN_MENU_STEP = 40;

const THUMBNAIL_COLUMN = "48px";

export type ListColumnWidths = Record<ListColumn, number>;

function initialWidths(): ListColumnWidths {
    return Object.fromEntries(
        Object.entries(LIST_COLUMN_WIDTHS).map(([column, range]) => [column, range.initial]),
    ) as ListColumnWidths;
}

/// Reads the saved widths. A column with no saved number takes its initial width, and a number beyond the range is clamped into it.
export function readColumnWidths(): ListColumnWidths {
    const widths = initialWidths();
    try {
        const stored: unknown = JSON.parse(window.localStorage.getItem(LIST_COLUMNS_KEY) ?? "null");
        if (typeof stored !== "object" || stored === null) return widths;
        for (const column of Object.keys(widths) as ListColumn[]) {
            const width = (stored as Record<string, unknown>)[column];
            if (typeof width === "number" && Number.isFinite(width))
                widths[column] = clampWidth(LIST_COLUMN_WIDTHS[column], width);
        }
    } catch {
        // Unreadable widths fall back to the initial ones, which does not hinder browsing.
    }
    return widths;
}

/// Saves the widths. Failing to save does not hinder browsing.
export function writeColumnWidths(widths: ListColumnWidths): void {
    try {
        window.localStorage.setItem(LIST_COLUMNS_KEY, JSON.stringify(widths));
    } catch {
        // Without saving, the widths hold only while this page is open.
    }
}

/// The grid template of the header and the rows. Each column keeps its width and what is left stays empty on the right;
/// when the listing is narrower than the columns, the name and the location shrink first, down to nothing if need be, as the name did before.
/// The other columns keep their widths, so when their total is wider than the listing, the rows scroll sideways.
export function listGridColumns(widths: ListColumnWidths, withPlace: boolean): string {
    const shrinking = (width: number) => `minmax(0, ${width}px)`;
    return [
        THUMBNAIL_COLUMN,
        shrinking(widths.name),
        ...(withPlace ? [shrinking(widths.place)] : []),
        `${widths.modified_at}px`,
        `${widths.size}px`,
        `${widths.kind}px`,
    ].join(" ");
}

/// The width a column is to have when an operation asks for `next`, starting from the width it shows.
/// Narrowing stops at the column's minimum, and leaves a column that shows no more than it as it is.
/// Widening keeps the saved width when that is wider, as it is while the column shrinks to fit the listing and has no room to grow.
export function nextColumnWidth(column: ListColumn, next: number, shown: number, saved: number): number {
    const range = LIST_COLUMN_WIDTHS[column];
    if (next < shown) return shown <= range.min ? saved : clampWidth(range, next);
    return Math.max(clampWidth(range, next), saved);
}

/// The widths of the list's columns on this device. `resize` changes only the screen, `commit` saves too, and `reset` returns a column to its initial width.
export function useColumnWidths() {
    const [widths, setWidths] = useState(readColumnWidths);
    const resize = useCallback((column: ListColumn, width: number) => {
        setWidths((current) => ({ ...current, [column]: clampWidth(LIST_COLUMN_WIDTHS[column], width) }));
    }, []);
    const commit = useCallback((column: ListColumn, width: number) => {
        // Only this column changes in what is saved; the others stay as saved, even when another tab of the same device changed them.
        const next = { ...readColumnWidths(), [column]: clampWidth(LIST_COLUMN_WIDTHS[column], width) };
        writeColumnWidths(next);
        setWidths((current) => ({ ...current, [column]: next[column] }));
    }, []);
    const reset = useCallback((column: ListColumn) => commit(column, LIST_COLUMN_WIDTHS[column].initial), [commit]);
    return { widths, resize, commit, reset };
}
