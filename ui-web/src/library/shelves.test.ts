import { QueryClient } from "@tanstack/react-query";
import { beforeEach, describe, expect, it, vi } from "vitest";

import type { EntryKindName } from "../location";
import { DEFAULT_PREFERENCES } from "./preferences";
import {
    createShelf,
    deleteShelf,
    folderSearchOf,
    hasFilterConditions,
    isNarrowing,
    narrowedByShelfSearch,
    narrowingConditionCount,
    newShelfValue,
    reorderShelves,
    replaceShelf,
    resolveShelfDisplay,
    type Shelf,
    type ShelfList,
    type ShelfValue,
    searchFilter,
    searchOffer,
    shelfConditionsOf,
    shelfInput,
    shelvesQuery,
    withConditions,
    withExclude,
    withinOffer,
    withShelfType,
    withLocation,
} from "./shelves";

const api = vi.hoisted(() => ({ POST: vi.fn(), PUT: vi.fn(), DELETE: vi.fn() }));
vi.mock("../api/client", async (original) => ({
    ...(await original<typeof import("../api/client")>()),
    api,
}));

const normal: ShelfValue = { type: "normal", scope: { locations: [], recursive: true }, filter: {}, display: {} };

describe("the conditions of a Shelf", () => {
    it("start at the root of every Library without locations, and read descendants unless flat", () => {
        expect(withConditions(normal, { tags: [] }, ["a", "b"])).toEqual({
            type: "normal",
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

    it("carry every condition into the Scope and the Filter and keep the value's type and display values", () => {
        const timeline: ShelfValue = { ...normal, type: "timeline", display: { sort: { key: "name", order: "asc" } } };
        expect(
            withConditions(
                timeline,
                {
                    locations: [{ libraryId: "a", path: "/x" }],
                    excludes: [{ libraryId: "a", path: "/x/old" }],
                    flat: true,
                    archives: true,
                    query: " cat ",
                    rating: "none",
                    tags: ["t"],
                    kinds: ["image"],
                },
                ["a", "b"],
            ),
        ).toEqual({
            type: "timeline",
            scope: {
                locations: [{ libraryId: "a", path: "/x" }],
                excludes: [{ libraryId: "a", path: "/x/old" }],
                recursive: false,
                insideArchives: true,
            },
            filter: { query: "cat", rating: "none", tags: ["t"], kinds: ["image"] },
            display: { sort: { key: "name", order: "asc" } },
        });
    });

    it("are read back from a Shelf's value with its locations as they are", () => {
        const value = withConditions(normal, { query: "x", tags: [] }, ["a", "b"]);
        expect(shelfConditionsOf(value)).toEqual({
            locations: [
                { libraryId: "a", path: "/" },
                { libraryId: "b", path: "/" },
            ],
            query: "x",
            tags: [],
        });
    });

    it("count a Filter condition, not a location or a scope, as a condition of the request", () => {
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
});

describe("a search", () => {
    it("makes a Filter of its terms, rating, tags, and kinds, and whitespace-only terms are none", () => {
        expect(searchFilter({ query: " cat  dog ", rating: "bad", tags: ["t"], kinds: ["image"], flat: true })).toEqual(
            {
                query: "cat  dog",
                rating: "bad",
                tags: ["t"],
                kinds: ["image"],
            },
        );
        expect(searchFilter({ query: " \t", tags: [], kinds: [] })).toEqual({});
    });

    it("narrows only when it has a term, a rating, a tag, or a kind, not by the two choices of folder view alone", () => {
        expect(isNarrowing(undefined)).toBe(false);
        expect(isNarrowing({ tags: [], flat: true, archives: true })).toBe(false);
        expect(isNarrowing({ tags: [], query: "  " })).toBe(false);
        for (const search of [
            { tags: [], query: "x" },
            { tags: [], rating: "none" as const },
            { tags: ["t"] },
            { tags: [], kinds: ["video" as const] },
        ])
            expect(isNarrowing(search)).toBe(true);
    });

    it("counts the conditions besides the terms that narrow the listing, not the insides of archives", () => {
        expect(narrowingConditionCount({ query: "x", archives: true, tags: [] })).toBe(0);
        expect(
            narrowingConditionCount({ flat: true, rating: "good", tags: ["t", "u"], kinds: ["image", "video"] }),
        ).toBe(5);
    });

    it("counts flat only while the search narrows something, since alone it lists the folder as it is", () => {
        expect(narrowingConditionCount({ flat: true, tags: [] })).toBe(0);
        expect(narrowingConditionCount({ flat: true, archives: true, tags: [] })).toBe(0);
        expect(narrowingConditionCount({ flat: true, query: "x", tags: [] })).toBe(1);
        expect(narrowingConditionCount({ flat: true, query: "  ", tags: [] })).toBe(0);
        expect(narrowingConditionCount({ flat: true, rating: "good", tags: [] })).toBe(2);
        expect(narrowingConditionCount({ flat: true, tags: ["t"] })).toBe(2);
        expect(narrowingConditionCount({ flat: true, kinds: ["image"], tags: [] })).toBe(2);
    });

    it("lists a folder from itself with the descendants unless flat and the insides of archives when asked, or lists the folder as it is", () => {
        expect(folderSearchOf(undefined)).toBeUndefined();
        expect(folderSearchOf({ tags: [], flat: true, archives: true })).toBeUndefined();
        expect(folderSearchOf({ tags: [], query: "x" })).toEqual({
            recursive: true,
            insideArchives: false,
            filter: { query: "x" },
        });
        expect(folderSearchOf({ tags: ["t"], flat: true, archives: true, kinds: ["image"] })).toEqual({
            recursive: false,
            insideArchives: false,
            filter: { tags: ["t"], kinds: ["image"] },
        });
        // The insides of archives are looked into only along with the descendants.
        expect(folderSearchOf({ tags: ["t"], archives: true })).toEqual({
            recursive: true,
            insideArchives: true,
            filter: { tags: ["t"] },
        });
    });
});

describe("a search in a Shelf", () => {
    const shelf = (filter: ShelfValue["filter"], scope: Partial<ShelfValue["scope"]> = {}): ShelfValue => ({
        type: "normal",
        scope: { locations: [{ libraryId: "a", path: "/x" }], recursive: false, ...scope },
        filter,
        display: {},
    });

    it("lists the Shelf as it is without a condition", () => {
        const value = shelf({ query: "cat" });
        expect(narrowedByShelfSearch(value, undefined)).toBe(value);
        expect(narrowedByShelfSearch(value, { tags: [], query: " " })).toBe(value);
        expect(narrowedByShelfSearch(value, { tags: [], flat: true, archives: true })).toBe(value);
    });

    it("keeps the Scope and joins the terms and the tag words of both", () => {
        const value = shelf({ query: "cat", tags: ["a", "b"] }, { insideArchives: true });
        expect(narrowedByShelfSearch(value, { tags: ["b", "c"], query: "dog", flat: true, archives: false })).toEqual({
            ...value,
            filter: { query: "cat dog", tags: ["a", "b", "c"] },
        });
    });

    it("keeps the kinds that both allow, and does not offer a kind the Shelf does not name", () => {
        const value = shelf({ kinds: ["image", "video"] });
        expect(searchOffer(value.filter)).toEqual({ rating: true, kinds: ["image", "video"] });
        expect(narrowedByShelfSearch(value, { tags: [], kinds: ["video"] }).filter.kinds).toEqual(["video"]);
        // A kind from a hand-written URL that the Shelf does not name is dropped, so the Shelf is not widened.
        expect(narrowedByShelfSearch(value, { tags: [], kinds: ["folder", "video"] }).filter.kinds).toEqual(["video"]);
        expect(narrowedByShelfSearch(value, { tags: [], kinds: ["folder"] })).toBe(value);
        expect(searchOffer({}).kinds).toEqual(["folder", "archive", "image", "video", "other"]);
    });

    it("offers no rating choice when the Shelf has one, and a rating in the URL does not replace it", () => {
        const value = shelf({ rating: "good" });
        expect(searchOffer(value.filter).rating).toBe(false);
        expect(withinOffer({ tags: [], rating: "bad" }, searchOffer(value.filter))).toEqual({ tags: [] });
        expect(narrowedByShelfSearch(value, { tags: [], rating: "bad" })).toBe(value);
        expect(narrowedByShelfSearch(shelf({}), { tags: [], rating: "bad" }).filter).toEqual({ rating: "bad" });
    });
});

describe("the type of a Shelf", () => {
    const locations = [{ libraryId: "a", path: "/" }];

    it("gives a new normal Shelf its locations without their descendants, and a new timeline Shelf the default Shelf's reading", () => {
        expect(newShelfValue("normal", locations)).toEqual({
            type: "normal",
            scope: { locations, recursive: false },
            filter: {},
            display: {},
        });
        expect(newShelfValue("timeline", locations)).toEqual({
            type: "timeline",
            scope: { locations, recursive: true, insideArchives: true },
            filter: { kinds: ["image", "video"] },
            display: {},
        });
    });

    it("keeps only the images and videos among the chosen kinds when it becomes timeline, or names both when none is chosen", () => {
        const value = (kinds?: EntryKindName[]) => ({
            ...newShelfValue("normal", locations),
            filter: kinds === undefined ? {} : { kinds },
        });
        expect(withShelfType(value(["folder", "image"]), "timeline").filter).toEqual({ kinds: ["image"] });
        expect(withShelfType(value(["video", "image"]), "timeline").filter).toEqual({ kinds: ["video", "image"] });
        expect(withShelfType(value(["folder"]), "timeline").filter).toEqual({ kinds: ["image", "video"] });
        expect(withShelfType(value(), "timeline").filter).toEqual({ kinds: ["image", "video"] });
        const timeline = withShelfType(value(["image"]), "timeline");
        expect(withShelfType(timeline, "normal")).toEqual({ ...timeline, type: "normal" });
        expect(withShelfType(timeline, "timeline")).toBe(timeline);
    });

    it("adds an excluded place once, as the last one", () => {
        const value = newShelfValue("normal", locations);
        const added = withExclude(value, { libraryId: "a", path: "/old" });
        expect(added?.scope.excludes).toEqual([{ libraryId: "a", path: "/old" }]);
        expect(withExclude(added as ShelfValue, { libraryId: "a", path: "/old" })).toBeUndefined();
        expect(withExclude(added as ShelfValue, { libraryId: "a", path: "/older" })?.scope.excludes).toHaveLength(2);
    });

    it("shows the excluded places as conditions", () => {
        const value = {
            ...newShelfValue("normal", locations),
            scope: { locations, excludes: [{ libraryId: "a", path: "/old" }] },
        };
        expect(shelfConditionsOf(value).excludes).toEqual([{ libraryId: "a", path: "/old" }]);
    });
});

describe("the display values of a Shelf", () => {
    it("takes each value from the Shelf, then from the display preferences of the set in use", () => {
        const display = {
            wide: { view: "list" as const, tileSize: 5 },
            sort: { key: "size" as const, order: "desc" as const },
        };
        expect(resolveShelfDisplay(DEFAULT_PREFERENCES, display, false)).toEqual({
            layout: "list",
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
        // The timeline Layout is the Shelf type's, so a value that names it lists as a grid.
        expect(resolveShelfDisplay(DEFAULT_PREFERENCES, { wide: { view: "timeline" } }, false).layout).toBe("grid");
    });
});

describe("the Shelf commands", () => {
    const shelf = (id: string, name = id): Shelf => ({
        id,
        name,
        type: "normal",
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
        await createShelf(client, shelfInput("  Cats ", newShelfValue("normal", [{ libraryId: "p", path: "/x" }])));
        expect(api.POST).toHaveBeenCalledWith("/shelves", {
            body: {
                name: "Cats",
                type: "normal",
                scope: { locations: [{ libraryId: "p", path: "/x" }], recursive: false },
                filter: {},
                display: {},
            },
        });
        expect(ids()).toEqual(["a:a", "b:b", "c:Cats"]);
    });

    it("replaces a Shelf in its place, deletes one, and caches the order the daemon returns", async () => {
        api.PUT.mockResolvedValueOnce(ok(shelf("a", "Albums")));
        await replaceShelf(client, "a", shelfInput("Albums", newShelfValue("normal", [{ libraryId: "p", path: "/" }])));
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
        const value = newShelfValue("normal", [{ libraryId: "p", path: "/x" }]);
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
        type: "normal",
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
        await createShelf(client, shelfInput("c", newShelfValue("normal", [{ libraryId: "p", path: "/" }])));
        expect(cached(client)?.defaultShelfId).toBe("t");
        api.PUT.mockResolvedValueOnce(ok(shelf("t")));
        await replaceShelf(client, "t", shelfInput("t", newShelfValue("normal", [{ libraryId: "p", path: "/" }])));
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
