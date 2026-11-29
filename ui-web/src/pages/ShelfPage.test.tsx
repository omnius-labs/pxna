// @vitest-environment jsdom
import { type QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { RouterProvider } from "@tanstack/react-router";
import { act, type ReactNode } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, expect, it, vi } from "vitest";

import { ListingNotices } from "../components/ListingNotices";
import type { Entry } from "../library/entries";
import { librariesQuery } from "../library/queries";
import { tagVocabularyQuery } from "../library/ratingTags";
import { lastUnsavedShelfLocation } from "../library/searchReturn";
import type { Selection } from "../library/selection";
import { type Shelf, shelvesQuery } from "../library/shelves";
import { testEntry } from "../testing/entries";
import { stubMatchMedia } from "../testing/preferences";
import { loadRouterAt } from "../testing/router";

const grid = vi.hoisted(() => ({
    source: undefined as unknown,
    place: undefined as unknown,
    expectIndex: undefined as unknown,
    tileSize: undefined as unknown,
}));
vi.mock("../components/AppShell", () => ({
    AppShell: ({ children, footer }: { children: ReactNode; footer: ReactNode }) => (
        <>
            {children}
            {footer}
        </>
    ),
}));
vi.mock("../components/StatusBar", () => ({
    StatusBar: ({ selectedCount }: { selectedCount: number }) => <footer>{selectedCount}</footer>,
}));
const select = (path: string) => ({
    items: new Map([[path, { size: 1, folder: false, readonly: false, entry: testEntry(path) }]]),
    anchor: 0,
});
vi.mock("../components/Grid", () => ({
    Grid: ({
        source,
        place,
        expectIndex,
        tileSize,
        onOpen,
        onSelectionChange,
    }: {
        source: unknown;
        place?: (entry: Entry) => string;
        expectIndex?: boolean;
        tileSize: number;
        onOpen: (entry: Entry) => void;
        onSelectionChange: (selection: Selection) => void;
    }) => {
        grid.source = source;
        grid.place = place;
        grid.expectIndex = expectIndex;
        grid.tileSize = tileSize;
        return (
            <>
                <button
                    type="button"
                    data-grid
                    onClick={() => onSelectionChange(select("/photos/videos/clip.mp4"))}
                    onDoubleClick={() =>
                        onOpen({
                            name: "clip.mp4",
                            path: "/photos/videos/clip.mp4",
                            kind: "file",
                            metadata: { size: 1, readonly: false, contentType: "video/mp4" },
                            file: { archive: false },
                        })
                    }
                >
                    clip.mp4
                </button>
                <button type="button" data-readonly onClick={() => onSelectionChange(select("/videos/x.mp4"))}>
                    x.mp4
                </button>
                <button
                    type="button"
                    data-folder
                    onClick={() => onOpen({ name: "sub", path: "/photos/videos/sub", kind: "folder" })}
                >
                    sub
                </button>
                <button
                    type="button"
                    data-archive
                    onClick={() =>
                        onOpen({ name: "book.zip", path: "/videos/book.zip", kind: "file", file: { archive: true } })
                    }
                >
                    book.zip
                </button>
            </>
        );
    },
}));
vi.mock("../components/List", () => ({ List: () => <span data-list /> }));
vi.mock("../components/Viewer", () => ({
    Viewer: ({
        location,
        source,
        onChange,
    }: {
        location: { view?: string };
        source: unknown;
        onChange: (view: string | undefined) => void;
    }) => (
        <>
            <span data-viewer>{location.view}</span>
            <span data-viewer-source>{JSON.stringify(source)}</span>
            <button type="button" data-next onClick={() => onChange("photos/videos/next.mp4")}>
                次
            </button>
            <button type="button" data-close onClick={() => onChange(undefined)}>
                閉じる
            </button>
        </>
    ),
}));

const libraries = [
    { id: "photos", name: "Photos", readonly: false },
    { id: "videos", name: "Videos", readonly: true },
];
const trips: Shelf = {
    id: "s1",
    name: "Trips",
    scope: {
        starts: [
            { libraryId: "photos", path: "/trips" },
            { libraryId: "videos", path: "/" },
        ],
        recursive: true,
        insideArchives: true,
    },
    filter: { kinds: ["image", "video"] },
    display: { wide: { view: "timeline", tileSize: 5 } },
};

async function harness(href: string, prepare?: (client: QueryClient) => void) {
    Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
    const host = document.createElement("div");
    document.body.append(host);
    const root = createRoot(host);
    const restore = stubMatchMedia(false);
    const router = await loadRouterAt(href);
    const client = router.options.context.queryClient;
    client.setQueryData(librariesQuery.queryKey, libraries);
    client.setQueryData(tagVocabularyQuery.queryKey, ["a", "b"]);
    client.setQueryData(shelvesQuery.queryKey, [trips]);
    prepare?.(client);
    await act(async () =>
        root.render(
            <QueryClientProvider client={client}>
                <RouterProvider router={router} />
            </QueryClientProvider>,
        ),
    );
    return {
        host,
        router,
        dispose: async () => {
            await act(async () => root.unmount());
            host.remove();
            router.history.destroy();
            client.clear();
            restore();
        },
    };
}
async function wait(assertion: () => void) {
    await vi.waitFor(async () => {
        await act(async () => {
            await Promise.resolve();
        });
        assertion();
    });
}
const key = (value: string) =>
    act(async () => {
        window.dispatchEvent(new KeyboardEvent("keydown", { key: value, bubbles: true }));
    });
const cancel = () =>
    act(async () =>
        [...document.querySelectorAll<HTMLButtonElement>("[role=dialog] button, [role=alertdialog] button")]
            .find((button) => button.textContent === "Cancel")!
            .click(),
    );
afterEach(() => {
    grid.source = undefined;
    grid.place = undefined;
    grid.expectIndex = undefined;
    grid.tileSize = undefined;
});

it.each(["/search", "/search?start=photos%2Fa&flat=1&archives=1"])(
    "an Unsaved Shelf whose only condition is its starts is not requested and prompts for input: %s",
    async (href) => {
        const h = await harness(href);
        try {
            expect(h.host.querySelector("[data-grid]")).toBeNull();
            expect(grid.source).toBeUndefined();
            expect(h.host.textContent).toContain("Enter a search term, or choose a rating, a tag, or a kind.");
        } finally {
            await h.dispose();
        }
    },
);

it.each(["rating=good", "tag=trip", "kind=image", "q=clip"])(
    "an Unsaved Shelf with a condition of its Filter lists without a name term (%s)",
    async (filter) => {
        const h = await harness(`/search?${filter}`);
        try {
            expect(h.host.querySelector("[data-grid]")).not.toBeNull();
        } finally {
            await h.dispose();
        }
    },
);

it("makes the Scope and the Filter of an Unsaved Shelf from its query", async () => {
    const h = await harness(
        "/search?start=photos%2Fvideos&flat=1&archives=1&q=clip&rating=good&tag=a&tag=b&kind=video",
    );
    try {
        expect(grid.source).toEqual({
            kind: "shelf",
            scope: { starts: [{ libraryId: "photos", path: "/videos" }], recursive: false, insideArchives: true },
            filter: { query: "clip", rating: "good", tags: ["a", "b"], kinds: ["video"] },
        });
        expect(grid.place).toBeUndefined();
        expect(grid.expectIndex).toBe(false);
    } finally {
        await h.dispose();
    }
});

it("starts at the root of every Library without a start, and shows the Library name in the parent folder", async () => {
    const h = await harness("/search?q=clip");
    try {
        expect(grid.source).toMatchObject({
            kind: "shelf",
            scope: {
                starts: [
                    { libraryId: "photos", path: "/" },
                    { libraryId: "videos", path: "/" },
                ],
                recursive: true,
            },
        });
        expect(grid.expectIndex).toBe(true);
        const place = grid.place as (entry: Entry) => string;
        expect(place(testEntry("/photos/a/b/x.png"))).toBe("Photos/a/b");
        expect(place(testEntry("/videos/x.mp4"))).toBe("Videos");
    } finally {
        await h.dispose();
    }
});

it("shows the parent folder relative to the start when there is one start", async () => {
    const h = await harness("/search?start=photos%2Fa&q=x");
    try {
        const place = grid.place as (entry: Entry) => string;
        expect(place(testEntry("/photos/a/x.png"))).toBe(".");
        expect(place(testEntry("/photos/a/b/x.png"))).toBe("b");
    } finally {
        await h.dispose();
    }
});

it("shows the parent folder of a flat Shelf with starts in several Libraries", async () => {
    const h = await harness("/search?start=photos%2Fa&start=videos&flat=1&q=x");
    try {
        const place = grid.place as (entry: Entry) => string;
        expect(place(testEntry("/photos/a/x.png"))).toBe("Photos/a");
    } finally {
        await h.dispose();
    }
});

it("lists a saved Shelf with its Scope and Filter as the daemon returned them, and its own display values", async () => {
    const h = await harness("/shelves/s1");
    try {
        expect(grid.source).toEqual({ kind: "shelf", scope: trips.scope, filter: trips.filter });
        // The timeline Layout is shown in the grid until it is built.
        expect(h.host.querySelector("[data-grid]")).not.toBeNull();
        expect(grid.tileSize).toBe(5);
        expect(h.host.querySelector("section[aria-label=Conditions]")?.textContent).toContain("2 starts");
    } finally {
        await h.dispose();
    }
});

it("shows a saved Shelf in the list when its Layout is the list", async () => {
    const h = await harness("/shelves/s2", (client) =>
        client.setQueryData(shelvesQuery.queryKey, [
            { ...trips, id: "s2", display: { wide: { view: "list" } } } satisfies Shelf,
        ]),
    );
    try {
        expect(h.host.querySelector("[data-list]")).not.toBeNull();
    } finally {
        await h.dispose();
    }
});

it("shows Not found for a Shelf the daemon does not return", async () => {
    const h = await harness("/shelves/gone");
    try {
        expect(h.host.textContent).toContain("This Shelf was not found.");
        expect(grid.source).toBeUndefined();
    } finally {
        await h.dispose();
    }
});

it("applies a changed condition of a saved Shelf to the listing at once", async () => {
    const h = await harness("/shelves/s1");
    try {
        const bar = () => h.host.querySelector("section[aria-label=Conditions]")!;
        await act(async () => bar().querySelector<HTMLButtonElement>("button")!.click());
        await act(async () => bar().querySelector<HTMLButtonElement>("#shelf-bar-flat")!.click());
        expect(grid.source).toMatchObject({ scope: { starts: trips.scope.starts, recursive: false } });
        expect(h.router.state.location.href).toBe("/shelves/s1");
    } finally {
        await h.dispose();
    }
});

it("opens the viewer, moves, and closes it while keeping the conditions", async () => {
    const h = await harness("/search?start=photos&q=clip");
    try {
        await act(async () =>
            h.host.querySelector("[data-grid]")!.dispatchEvent(new MouseEvent("dblclick", { bubbles: true })),
        );
        await wait(() =>
            expect(h.router.state.location.href).toBe("/search?start=photos&q=clip&view=photos%2Fvideos%2Fclip.mp4"),
        );
        expect(h.host.querySelector("[data-viewer]")?.textContent).toBe("photos/videos/clip.mp4");
        await act(async () => h.host.querySelector<HTMLButtonElement>("[data-next]")!.click());
        await wait(() =>
            expect(h.router.state.location.href).toBe("/search?start=photos&q=clip&view=photos%2Fvideos%2Fnext.mp4"),
        );
        await act(async () => h.host.querySelector<HTMLButtonElement>("[data-close]")!.click());
        await wait(() => expect(h.router.state.location.href).toBe("/search?start=photos&q=clip"));
    } finally {
        await h.dispose();
    }
});

it("opens the viewer of a saved Shelf at its URL", async () => {
    const h = await harness("/shelves/s1");
    try {
        await act(async () =>
            h.host.querySelector("[data-grid]")!.dispatchEvent(new MouseEvent("dblclick", { bubbles: true })),
        );
        await wait(() => expect(h.router.state.location.href).toBe("/shelves/s1?view=photos%2Fvideos%2Fclip.mp4"));
    } finally {
        await h.dispose();
    }
});

it("opens a folder and an archive of the results in folder view", async () => {
    const h = await harness("/search?q=sub");
    try {
        await act(async () => h.host.querySelector<HTMLButtonElement>("[data-folder]")!.click());
        await wait(() => expect(h.router.state.location.pathname).toBe("/browse/photos/videos/sub"));
    } finally {
        await h.dispose();
    }
    const archive = await harness("/search?q=book");
    try {
        await act(async () => archive.host.querySelector<HTMLButtonElement>("[data-archive]")!.click());
        await wait(() => expect(archive.router.state.location.pathname).toBe("/browse/videos/book.zip"));
    } finally {
        await archive.dispose();
    }
});

it("drops the selection when a condition changes and keeps it when only the viewer changes", async () => {
    const h = await harness("/search?start=photos&q=clip");
    const choose = async () => {
        await act(async () => h.host.querySelector<HTMLButtonElement>("[data-grid]")!.click());
        expect(h.host.querySelector("footer")?.textContent).toBe("1");
    };
    const go = async (href: string) => {
        await act(async () => h.router.navigate({ href }));
        await wait(() => expect(h.router.state.location.href).toBe(href));
    };
    try {
        await choose();
        await go("/search?start=photos&flat=1&q=clip");
        expect(h.host.querySelector("footer")?.textContent).toBe("0");
        await choose();
        await go("/search?start=photos&flat=1&q=clip&view=photos%2Fvideos%2Fclip.mp4");
        expect(h.host.querySelector("footer")?.textContent).toBe("1");
        await go("/search?start=photos&start=videos&flat=1&q=clip");
        expect(h.host.querySelector("footer")?.textContent).toBe("0");
        await choose();
        await go("/search?start=photos&start=videos&flat=1&q=clip&kind=image");
        expect(h.host.querySelector("footer")?.textContent).toBe("0");
    } finally {
        await h.dispose();
    }
});

it("renames and deletes an Entry of a writable Library, and offers neither in a read-only Library", async () => {
    const h = await harness("/search?q=clip");
    try {
        await act(async () => h.host.querySelector<HTMLButtonElement>("[data-grid]")!.click());
        await key("F2");
        await wait(() => expect(document.querySelector('input[aria-label="Name"]')).not.toBeNull());
        await cancel();
        await wait(() => expect(document.querySelector('input[aria-label="Name"]')).toBeNull());
        await key("Delete");
        await wait(() => expect(document.querySelector('[role="alertdialog"]')).not.toBeNull());
        await cancel();
        await wait(() => expect(document.querySelector('[role="alertdialog"]')).toBeNull());
        await act(async () => h.host.querySelector<HTMLButtonElement>("[data-readonly]")!.click());
        await key("F2");
        await key("Delete");
        expect(document.querySelector('input[aria-label="Name"]')).toBeNull();
        expect(document.querySelector('[role="alertdialog"]')).toBeNull();
    } finally {
        await h.dispose();
    }
});

it("remembers the Unsaved Shelf it opened without the Entry in the viewer", async () => {
    const h = await harness("/search?start=photos&q=clip&tag=a&view=photos%2Fx.png");
    try {
        expect(lastUnsavedShelfLocation()).toEqual({
            starts: [{ libraryId: "photos", path: "/" }],
            query: "clip",
            tags: ["a"],
        });
    } finally {
        await h.dispose();
    }
});

it("writes a changed condition of an Unsaved Shelf into its URL, replacing it and closing the viewer", async () => {
    const h = await harness("/search?q=clip&layout=list&view=photos%2Fx.png");
    try {
        const length = h.router.history.length;
        const bar = () => h.host.querySelector("section[aria-label=Conditions]")!;
        await act(async () => bar().querySelector<HTMLButtonElement>("button")!.click());
        await act(async () => bar().querySelector<HTMLButtonElement>("#shelf-bar-archives")!.click());
        await wait(() => expect(h.router.state.location.href).toBe("/search?archives=1&q=clip&layout=list"));
        expect(h.router.history.length).toBe(length);
    } finally {
        await h.dispose();
    }
});

it("lists the missing starts with their Library names above the results", async () => {
    const h = await harness("/search?q=x", () => {});
    const host = document.createElement("div");
    document.body.append(host);
    const root = createRoot(host);
    try {
        await act(async () =>
            root.render(
                <QueryClientProvider client={h.router.options.context.queryClient}>
                    <ListingNotices
                        truncated={true}
                        indexing={true}
                        missing={[
                            { libraryId: "photos", path: "/gone" },
                            { libraryId: "lost", path: "/" },
                        ]}
                    />
                </QueryClientProvider>,
            ),
        );
        expect(host.textContent).toContain("The index is being built");
        expect(host.textContent).toContain("Move the starts deeper");
        expect(host.textContent).toContain("These starts no longer exist:");
        expect([...host.querySelectorAll("li")].map((item) => item.textContent)).toEqual(["Photos/gone", "lost"]);
    } finally {
        await act(async () => root.unmount());
        host.remove();
        await h.dispose();
    }
});
