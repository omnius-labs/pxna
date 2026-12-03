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
    type SearchConditions,
    type SearchQuery,
    safeRedirect,
    scopedKey,
    searchConditions,
    shelfHref,
    viewKey,
} from "./location";
import { loadRouterAt } from "./testing/router";

/// 位置を URL にしてルータで開き、ルータが復号した値から位置へ戻す。
async function roundTrip(location: BrowseLocation): Promise<BrowseLocation> {
    const router = await loadRouterAt(browseHref(location));
    const match = router.state.matches.at(-1);
    const params = match?.params as { libraryId: string; _splat?: string };
    const search = router.state.location.search as { view?: string; reveal?: string } & SearchQuery;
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

describe("search in the URL", () => {
    /// Opens `location` as a folder's URL and reads its search back from what the router decoded.
    async function folderSearch(href: string): Promise<SearchConditions | undefined> {
        const router = await loadRouterAt(href);
        return searchConditions(router.state.location.search as SearchQuery, "folder");
    }
    async function shelfSearch(href: string): Promise<SearchConditions | undefined> {
        const router = await loadRouterAt(href);
        return searchConditions(router.state.location.search as SearchQuery, "normalShelf");
    }

    it.each<SearchConditions>([
        { tags: [], query: "#?%/ 日本語" },
        { tags: ["1e3", "旅行 2026"], query: "1e3", rating: "none", kinds: ["archive", "image"] },
        { tags: [], flat: true, archives: true, kinds: ["image", "video"] },
    ])("round-trips %j through a folder's URL", async (search) => {
        const location: BrowseLocation = { libraryId: "photos", path: "/a b", view: "x.jpg", search };
        expect(await roundTrip(location)).toEqual(location);
    });

    it("writes every query of a folder's search in a readable form, after view and reveal", () => {
        expect(
            browseHref({
                libraryId: "photos",
                path: "/a",
                view: "b.jpg",
                reveal: "b.jpg",
                search: {
                    flat: true,
                    archives: true,
                    query: " alpha ",
                    rating: "good",
                    tags: ["x", "y"],
                    kinds: ["image", "video"],
                },
            }),
        ).toBe(
            "/browse/photos/a?view=b.jpg&reveal=b.jpg&flat=1&archives=1&q=alpha&rating=good&tag=x&tag=y&kind=image&kind=video",
        );
    });

    it("treats terms that are only whitespace as none, and writes nothing for a search with no condition", () => {
        expect(browseHref({ libraryId: "photos", path: "/", search: { query: "  \t", tags: [] } })).toBe(
            "/browse/photos",
        );
        expect(shelfHref("s1", undefined, undefined, undefined, { tags: [], query: " " })).toBe("/shelves/s1");
    });

    it("is none while the URL has no query of a search, and an open bar with no condition when its values are all dropped", async () => {
        expect(await folderSearch("/browse/photos/a?view=b.jpg")).toBeUndefined();
        expect(await folderSearch("/browse/photos/a?q=%20&rating=great&tag=%20&kind=book&flat=yes")).toEqual({
            tags: [],
        });
    });

    it("drops repeated tags and unknown kinds, and keeps the last term and rating", async () => {
        expect(
            await folderSearch(
                "/browse/photos?q=a&q=b&rating=good&rating=bad&tag=x&tag=x&tag=y&kind=folder&kind=book&kind=image",
            ),
        ).toEqual({ tags: ["x", "y"], query: "b", rating: "bad", kinds: ["folder", "image"] });
    });

    it("reads flat in folder view and archives in folder view and a normal Shelf", async () => {
        expect(await folderSearch("/browse/photos?q=a&flat=1&archives=1")).toEqual({
            tags: [],
            query: "a",
            flat: true,
            archives: true,
        });
        expect(await shelfSearch("/shelves/s1?q=a&flat=1&archives=1")).toEqual({
            tags: [],
            query: "a",
            archives: true,
        });
        expect(await shelfSearch("/shelves/s1?flat=1&archives=1")).toEqual({ tags: [], archives: true });
        expect(
            shelfHref("s1", undefined, undefined, undefined, { tags: [], query: "a", flat: true, archives: true }),
        ).toBe("/shelves/s1?archives=1&q=a");
    });

    it("puts a Shelf's search after its node, viewer, and month", () => {
        expect(
            shelfHref(
                "s1",
                "p/x.png",
                "2024-05",
                { libraryId: "photos", path: "/" },
                {
                    tags: ["t"],
                    rating: "none",
                    kinds: ["image"],
                    query: "cat",
                },
            ),
        ).toBe("/shelves/s1?node=photos&view=p%2Fx.png&month=2024-05&q=cat&rating=none&tag=t&kind=image");
    });

    it("puts the node of a saved Shelf in its URL as a Library id and a path without the leading slash", () => {
        expect(shelfHref("s1", undefined, undefined, { libraryId: "photos", path: "/a/b c" })).toBe(
            "/shelves/s1?node=photos%2Fa%2Fb+c",
        );
        expect(shelfHref("s1", "p/x.png", "2024-05", { libraryId: "photos", path: "/" })).toBe(
            "/shelves/s1?node=photos&view=p%2Fx.png&month=2024-05",
        );
    });

    it("puts only the viewer and the month in a Shelf's URL when there is no search", () => {
        expect(shelfHref("s 1")).toBe("/shelves/s%201");
        expect(shelfHref("s1", "p/a b.jpg")).toBe("/shelves/s1?view=p%2Fa+b.jpg");
        expect(shelfHref("s1", undefined, "2024-05")).toBe("/shelves/s1?month=2024-05");
        expect(shelfHref("s1", undefined, "2024-13")).toBe("/shelves/s1");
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
