import { QueryClient } from "@tanstack/react-query";
import { beforeEach, describe, expect, it, vi } from "vitest";

import { DEFAULT_PREFERENCES } from "./preferences";
import {
    createShelf,
    deleteShelf,
    hasFilterConditions,
    locationShelfValue,
    narrowingConditionCount,
    reorderShelves,
    replaceShelf,
    resolveShelfDisplay,
    type Shelf,
    type ShelfList,
    shelfInput,
    shelvesQuery,
    unsavedShelfLocationOf,
    unsavedShelfValue,
    withLocation,
} from "./shelves";

const api = vi.hoisted(() => ({ POST: vi.fn(), PUT: vi.fn(), DELETE: vi.fn() }));
vi.mock("../api/client", async (original) => ({
    ...(await original<typeof import("../api/client")>()),
    api,
}));

describe("the value of an Unsaved Shelf", () => {
    it("starts at the root of every Library without locations, and reads descendants unless flat", () => {
        expect(unsavedShelfValue({ tags: [] }, ["a", "b"])).toEqual({
            scope: {
                locations: [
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
                    locations: [{ libraryId: "a", path: "/x" }],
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
            scope: { locations: [{ libraryId: "a", path: "/x" }], recursive: false, insideArchives: true },
            filter: { query: "cat", rating: "none", tags: ["t"], kinds: ["image"] },
            display: { wide: { view: "list" }, narrow: { view: "list" } },
        });
    });

    it("writes every Library's root back as no locations, and a saved Shelf's locations as they are", () => {
        const value = unsavedShelfValue({ query: "x", tags: [] }, ["a", "b"]);
        expect(unsavedShelfLocationOf(value, ["a", "b"], undefined)).toEqual({ query: "x", tags: [] });
        expect(unsavedShelfLocationOf(value, undefined, "grid")).toEqual({
            locations: [
                { libraryId: "a", path: "/" },
                { libraryId: "b", path: "/" },
            ],
            query: "x",
            tags: [],
            layout: "grid",
        });
    });

    it("counts a Filter condition, not a location or a scope, as a condition of the request", () => {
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
                locations: [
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

describe("the Shelf commands", () => {
    const shelf = (id: string, name = id): Shelf => ({
        id,
        name,
        scope: { locations: [{ libraryId: "p", path: "/" }] },
        filter: {},
        display: {},
    });
    const ok = (data: unknown, status = 200) => ({ data, response: new Response(null, { status }) });
    let client: QueryClient;
    beforeEach(() => {
        client = new QueryClient();
        client.setQueryData(shelvesQuery.queryKey, { shelves: [shelf("a"), shelf("b")] });
        for (const fn of Object.values(api)) fn.mockReset();
    });
    const ids = () =>
        client.getQueryData<ShelfList>(shelvesQuery.queryKey)?.shelves.map((item) => `${item.id}:${item.name}`);

    it("creates a Shelf with a trimmed name and puts it last", async () => {
        api.POST.mockResolvedValue(ok(shelf("c", "Cats"), 201));
        await createShelf(client, shelfInput("  Cats ", locationShelfValue({ libraryId: "p", path: "/x" })));
        expect(api.POST).toHaveBeenCalledWith("/shelves", {
            body: {
                name: "Cats",
                scope: { locations: [{ libraryId: "p", path: "/x" }], recursive: true },
                filter: {},
                display: {},
            },
        });
        expect(ids()).toEqual(["a:a", "b:b", "c:Cats"]);
    });

    it("replaces a Shelf in its place, deletes one, and caches the order the daemon returns", async () => {
        api.PUT.mockResolvedValueOnce(ok(shelf("a", "Albums")));
        await replaceShelf(client, "a", shelfInput("Albums", locationShelfValue({ libraryId: "p", path: "/" })));
        expect(api.PUT).toHaveBeenLastCalledWith(
            "/shelves/{shelfId}",
            expect.objectContaining({ params: { path: { shelfId: "a" } } }),
        );
        expect(ids()).toEqual(["a:Albums", "b:b"]);
        api.PUT.mockResolvedValueOnce(ok({ shelves: [shelf("b"), shelf("a", "Albums")] }));
        await reorderShelves(client, ["b", "a"]);
        expect(api.PUT).toHaveBeenLastCalledWith("/shelves/order", { body: { ids: ["b", "a"] } });
        expect(ids()).toEqual(["b:b", "a:Albums"]);
        api.DELETE.mockResolvedValue(ok(undefined, 204));
        await deleteShelf(client, "b");
        expect(ids()).toEqual(["a:Albums"]);
    });

    it("leaves the cached list as it was when a command fails", async () => {
        const failed = { error: { code: "InvalidRequest" }, response: new Response(null, { status: 400 }) };
        api.PUT.mockResolvedValue(failed);
        api.DELETE.mockResolvedValue(failed);
        await expect(reorderShelves(client, ["b", "a"])).rejects.toMatchObject({ status: 400 });
        await expect(deleteShelf(client, "a")).rejects.toMatchObject({ status: 400 });
        expect(ids()).toEqual(["a:a", "b:b"]);
    });

    it("adds a location once", () => {
        const value = locationShelfValue({ libraryId: "p", path: "/x" });
        expect(withLocation(value, { libraryId: "p", path: "/x" })).toBeUndefined();
        expect(withLocation(value, { libraryId: "q", path: "/x" })?.scope.locations).toEqual([
            { libraryId: "p", path: "/x" },
            { libraryId: "q", path: "/x" },
        ]);
    });
});

describe("the default Shelf in the cached list", () => {
    const shelf = (id: string): Shelf => ({
        id,
        name: id,
        scope: { locations: [{ libraryId: "p", path: "/" }] },
        filter: {},
        display: {},
    });
    const ok = (data: unknown, status = 200) => ({ data, response: new Response(null, { status }) });
    const cached = (client: QueryClient) => client.getQueryData<ShelfList>(shelvesQuery.queryKey);

    it("keeps the default id after a create and a replace, takes the reorder's, and drops it with the default Shelf", async () => {
        const client = new QueryClient();
        client.setQueryData<ShelfList>(shelvesQuery.queryKey, {
            shelves: [shelf("t"), shelf("b")],
            defaultShelfId: "t",
        });
        api.POST.mockResolvedValue(ok(shelf("c"), 201));
        await createShelf(client, shelfInput("c", locationShelfValue({ libraryId: "p", path: "/" })));
        expect(cached(client)?.defaultShelfId).toBe("t");
        api.PUT.mockResolvedValueOnce(ok(shelf("t")));
        await replaceShelf(client, "t", shelfInput("t", locationShelfValue({ libraryId: "p", path: "/" })));
        expect(cached(client)?.defaultShelfId).toBe("t");
        api.PUT.mockResolvedValueOnce(ok({ shelves: [shelf("c"), shelf("t"), shelf("b")], defaultShelfId: "t" }));
        await reorderShelves(client, ["c", "t", "b"]);
        expect(cached(client)).toEqual({ shelves: [shelf("c"), shelf("t"), shelf("b")], defaultShelfId: "t" });
        api.DELETE.mockResolvedValue(ok(undefined, 204));
        await deleteShelf(client, "b");
        expect(cached(client)?.defaultShelfId).toBe("t");
        await deleteShelf(client, "t");
        expect(cached(client)).toEqual({ shelves: [shelf("c")] });
    });
});
