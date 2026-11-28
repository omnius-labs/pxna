import { describe, expect, it } from "vitest";

import { DEFAULT_PREFERENCES } from "./preferences";
import {
    hasFilterConditions,
    narrowingConditionCount,
    resolveShelfDisplay,
    unsavedShelfLocationOf,
    unsavedShelfValue,
} from "./shelves";

describe("the value of an Unsaved Shelf", () => {
    it("starts at the root of every Library without starts, and reads descendants unless flat", () => {
        expect(unsavedShelfValue({ tags: [] }, ["a", "b"])).toEqual({
            scope: {
                starts: [
                    { libraryId: "a", path: "/" },
                    { libraryId: "b", path: "/" },
                ],
                recursive: true,
                insideArchives: false,
            },
            filter: {},
            display: {},
        });
    });

    it("carries every condition, and the Layout into both sets", () => {
        expect(
            unsavedShelfValue(
                {
                    starts: [{ libraryId: "a", path: "/x" }],
                    flat: true,
                    archives: true,
                    query: " cat ",
                    rating: "none",
                    tags: ["t"],
                    kinds: ["image"],
                    layout: "list",
                },
                ["a", "b"],
            ),
        ).toEqual({
            scope: { starts: [{ libraryId: "a", path: "/x" }], recursive: false, insideArchives: true },
            filter: { query: "cat", rating: "none", tags: ["t"], kinds: ["image"] },
            display: { wide: { view: "list" }, narrow: { view: "list" } },
        });
    });

    it("writes every Library's root back as no starts, and a saved Shelf's starts as they are", () => {
        const value = unsavedShelfValue({ query: "x", tags: [] }, ["a", "b"]);
        expect(unsavedShelfLocationOf(value, ["a", "b"], undefined)).toEqual({ query: "x", tags: [] });
        expect(unsavedShelfLocationOf(value, undefined, "grid")).toEqual({
            starts: [
                { libraryId: "a", path: "/" },
                { libraryId: "b", path: "/" },
            ],
            query: "x",
            tags: [],
            layout: "grid",
        });
    });

    it("counts a Filter condition, not a start or a scope, as a condition of the request", () => {
        expect(hasFilterConditions({})).toBe(false);
        expect(hasFilterConditions({ query: "  " })).toBe(false);
        for (const filter of [
            { query: "x" },
            { rating: "good" as const },
            { tags: ["t"] },
            { kinds: ["image" as const] },
        ])
            expect(hasFilterConditions(filter)).toBe(true);
    });

    it("counts the conditions besides the terms that narrow the listing", () => {
        expect(narrowingConditionCount({ query: "x", archives: true, tags: [] })).toBe(0);
        expect(
            narrowingConditionCount({
                starts: [
                    { libraryId: "a", path: "/" },
                    { libraryId: "b", path: "/" },
                ],
                flat: true,
                rating: "good",
                tags: ["t", "u"],
                kinds: ["image", "video"],
            }),
        ).toBe(6);
    });
});

describe("the display values of a Shelf", () => {
    it("takes each value from the Shelf, then from the display preferences of the set in use", () => {
        const display = {
            wide: { view: "timeline" as const, tileSize: 5 },
            sort: { key: "size" as const, order: "desc" as const },
        };
        expect(resolveShelfDisplay(DEFAULT_PREFERENCES, display, false)).toEqual({
            layout: "timeline",
            tileSize: 5,
            thumbnailShape: "crop",
            sort: { key: "size", order: "desc" },
        });
        expect(resolveShelfDisplay(DEFAULT_PREFERENCES, display, true)).toEqual({
            layout: "grid",
            tileSize: 3,
            thumbnailShape: "crop",
            sort: { key: "size", order: "desc" },
        });
        expect(resolveShelfDisplay(DEFAULT_PREFERENCES, {}, false).sort).toEqual({ key: "name", order: "asc" });
    });
});
