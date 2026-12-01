import { describe, expect, it } from "vitest";

import {
    type BrowseLocation,
    browseHref,
    browseLocation,
    CROSS_LIBRARY_SCOPE,
    entryAddress,
    groupByLibrary,
    parentPath,
    relativePath,
    safeRedirect,
    scopedKey,
    shelfHref,
    type UnsavedShelfLocation,
    unsavedShelfHref,
    unsavedShelfLocation,
    viewKey,
} from "./location";
import { loadRouterAt } from "./testing/router";

/// 位置を URL にしてルータで開き、ルータが復号した値から位置へ戻す。
async function roundTrip(location: BrowseLocation): Promise<BrowseLocation> {
    const router = await loadRouterAt(browseHref(location));
    const match = router.state.matches.at(-1);
    const params = match?.params as { libraryId: string; _splat?: string };
    const search = router.state.location.search as { view?: string; reveal?: string };
    return browseLocation(params.libraryId, params._splat, search);
}

describe("location", () => {
    it.each<BrowseLocation>([
        { libraryId: "photos", path: "/" },
        { libraryId: "photos", path: "/2024/trip" },
        { libraryId: "photos", path: "/a b/c d", view: "x y.jpg" },
        { libraryId: "photos", path: "/100%/50% off", view: "100%.png" },
        { libraryId: "photos", path: "/#tag/what?", view: "a#b?c&d=e.jpg" },
        { libraryId: "photos", path: "/写真/旅行", view: "日本語.jpg" },
        { libraryId: "photos", path: "/books/vol1.zip/inner/chapter 1", view: "001.png" },
        { libraryId: "my.lib-1_x", path: "/1e3", view: "1e3" },
        { libraryId: "photos", path: "/+plus+", view: "a+b.jpg" },
    ])("round-trips $libraryId $path $view", async (location) => {
        expect(await roundTrip(location)).toEqual(location);
    });

    it("builds a readable URL", () => {
        expect(browseHref({ libraryId: "photos", path: "/a b/c#d", view: "x.jpg" })).toBe(
            "/browse/photos/a%20b/c%23d?view=x.jpg",
        );
        expect(browseHref({ libraryId: "photos", path: "/" })).toBe("/browse/photos");
    });

    it("accepts only same-origin redirects", () => {
        expect(safeRedirect("/browse/photos/a")).toBe("/browse/photos/a");
        expect(safeRedirect(undefined)).toBe("/");
        expect(safeRedirect("https://evil.example/")).toBe("/");
        expect(safeRedirect("//evil.example/")).toBe("/");
        expect(safeRedirect("/\\evil.example/")).toBe("/");
    });
});

describe("Unsaved Shelf location", () => {
    it.each<UnsavedShelfLocation>([
        { tags: [] },
        {
            starts: [
                { libraryId: "photos", path: "/a b/日本語" },
                { libraryId: "other", path: "/" },
            ],
            query: "#?%/ 日本語",
            flat: true,
            archives: true,
            view: "photos/b/#?%.png",
            tags: [],
        },
        {
            starts: [{ libraryId: "my.lib-1_x", path: "/1e3" }],
            query: "1e3",
            rating: "none",
            tags: ["1e3", "旅行 2026"],
            kinds: ["archive", "image"],
            layout: "list",
        },
    ])("round-trips %j", async (location) => {
        const router = await loadRouterAt(unsavedShelfHref(location));
        expect(unsavedShelfLocation(router.state.location.search as never)).toEqual(location);
    });

    it("writes every key of the query in a readable form", () => {
        expect(
            unsavedShelfHref({
                starts: [
                    { libraryId: "p", path: "/" },
                    { libraryId: "q", path: "/a/b" },
                ],
                flat: true,
                archives: true,
                query: " alpha ",
                rating: "good",
                tags: ["x", "y"],
                kinds: ["image", "video"],
                layout: "timeline",
                view: "p/c.jpg",
            }),
        ).toBe(
            "/search?start=p&start=q%2Fa%2Fb&flat=1&archives=1&q=alpha&rating=good&tag=x&tag=y&kind=image&kind=video&layout=timeline&view=p%2Fc.jpg",
        );
        expect(unsavedShelfHref({ query: "  ", tags: [] })).toBe("/search");
    });

    it("drops empty and repeated values and ignores unknown ones", async () => {
        const router = await loadRouterAt(
            "/search?start=&start=p%2Fa&start=p%2Fa%2F&rating=great&tag=%20&kind=folder&kind=book&layout=shelf&flat=yes",
        );
        expect(unsavedShelfLocation(router.state.location.search as never)).toEqual({
            starts: [{ libraryId: "p", path: "/a" }],
            tags: [],
            kinds: ["folder"],
        });
    });

    it("puts the node of a saved Shelf in its URL as a Library id and a path without the leading slash", () => {
        expect(shelfHref("s1", undefined, undefined, { libraryId: "photos", path: "/a/b c" })).toBe(
            "/shelves/s1?node=photos%2Fa%2Fb+c",
        );
        expect(shelfHref("s1", "p/x.png", "2024-05", { libraryId: "photos", path: "/" })).toBe(
            "/shelves/s1?node=photos&view=p%2Fx.png&month=2024-05",
        );
    });

    it("carries the excluded places of an Unsaved Shelf in the query as the starts are", async () => {
        const location: UnsavedShelfLocation = {
            tags: [],
            starts: [{ libraryId: "p", path: "/a" }],
            excludes: [
                { libraryId: "p", path: "/a/cache" },
                { libraryId: "q", path: "/" },
            ],
        };
        expect(unsavedShelfHref(location)).toBe("/search?start=p%2Fa&exclude=p%2Fa%2Fcache&exclude=q");
        const router = await loadRouterAt(unsavedShelfHref(location));
        expect(unsavedShelfLocation(router.state.location.search as never)).toEqual(location);
    });

    it("puts only the viewer and the month in a saved Shelf's URL", () => {
        expect(shelfHref("s 1")).toBe("/shelves/s%201");
        expect(shelfHref("s1", "p/a b.jpg")).toBe("/shelves/s1?view=p%2Fa+b.jpg");
        expect(shelfHref("s1", undefined, "2024-05")).toBe("/shelves/s1?month=2024-05");
        expect(shelfHref("s1", undefined, "2024-13")).toBe("/shelves/s1");
    });

    it("carries the month of an Unsaved Shelf and drops a malformed one", async () => {
        const location: UnsavedShelfLocation = { tags: [], kinds: ["image"], layout: "timeline", month: "2024-05" };
        expect(unsavedShelfHref(location)).toBe("/search?kind=image&layout=timeline&month=2024-05");
        const router = await loadRouterAt(unsavedShelfHref(location));
        expect(unsavedShelfLocation(router.state.location.search as never)).toEqual(location);
        const malformed = await loadRouterAt("/search?q=x&month=2024-5");
        expect(unsavedShelfLocation(malformed.state.location.search as never)).toEqual({ query: "x", tags: [] });
    });
});
it.each([
    ["/a", "/a/b/c.jpg", "b/c.jpg"],
    ["/", "/a/b.jpg", "a/b.jpg"],
    ["/a", "/a/b.jpg", "b.jpg"],
])("相対パスを求める %s %s", (base, path, expected) => {
    expect(relativePath(base, path)).toBe(expected);
});

describe("timeline location", () => {
    it("splits a timeline key into the Library and the Library path", () => {
        expect(scopedKey("my.lib", "/a/b.jpg")).toBe("/my.lib/a/b.jpg");
        expect(entryAddress(CROSS_LIBRARY_SCOPE, "/my.lib/a/b.jpg")).toEqual({ libraryId: "my.lib", path: "/a/b.jpg" });
        expect(entryAddress("photos", "/a/b.jpg")).toEqual({ libraryId: "photos", path: "/a/b.jpg" });
        expect(entryAddress(CROSS_LIBRARY_SCOPE, "/root")).toEqual({ libraryId: "root", path: "/" });
        const groups = groupByLibrary(
            CROSS_LIBRARY_SCOPE,
            new Map([
                ["/a/1", 1],
                ["/b/2", 2],
                ["/a/3", 3],
            ]),
        );
        expect([...groups].map(([id, group]) => [id, [...group]])).toEqual([
            [
                "a",
                [
                    ["/1", 1],
                    ["/3", 3],
                ],
            ],
            ["b", [["/2", 2]]],
        ]);
    });

    it("maps an opened entry back to a Library path and finds its parent", () => {
        expect(viewKey("a/b.jpg")).toBe("/a/b.jpg");
        expect(parentPath("/a/b.jpg")).toBe("/a");
        expect(parentPath("/b.jpg")).toBe("/");
        expect(parentPath("/books/vol1.zip/inner/1.png")).toBe("/books/vol1.zip/inner");
    });
});
