// @vitest-environment jsdom
import { type QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { RouterProvider } from "@tanstack/react-router";
import { act, type ReactNode } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, expect, it, vi } from "vitest";

import { ListingNotices } from "../components/ListingNotices";
import { requestPanelUnfold } from "../library/conditionsPanel";
import type { Entry } from "../library/entries";
import { librariesQuery } from "../library/queries";
import { tagVocabularyQuery } from "../library/ratingTags";
import { lastUnsavedShelfLocation } from "../library/searchReturn";
import type { Selection } from "../library/selection";
import { type Shelf, shelvesQuery } from "../library/shelves";
import { timelineStatusQuery } from "../library/timeline";
import { testEntry } from "../testing/entries";
import { entryPage } from "../testing/entryPages";
import { seedFolderSettings, stubMatchMedia, stubResizeObserver } from "../testing/preferences";
import { loadRouterAt } from "../testing/router";

const grid = vi.hoisted(() => ({
    source: undefined as unknown,
    place: undefined as unknown,
    expectIndex: undefined as unknown,
    tileSize: undefined as unknown,
    shape: undefined as unknown,
}));
const shell = vi.hoisted(() => ({
    shelf: undefined as
        | {
              months?: { onSelectMonth: (month: string) => void };
              panel?: ReactNode;
              unsaved?: boolean;
              entering?: boolean;
              nodes?: {
                  starts: unknown;
                  excludes: unknown;
                  node: unknown;
                  onSelect: (node: { libraryId: string; path: string }) => void;
                  ignore?: (place: { libraryId: string; path: string }) => void;
              };
          }
        | undefined,
}));
vi.mock("../components/AppShell", () => ({
    forgetDrawerRequest: () => {},
    AppShell: ({
        children,
        footer,
        actions,
        shelf,
    }: {
        children: ReactNode;
        footer: ReactNode;
        actions: ReactNode;
        shelf?: typeof shell.shelf;
    }) => {
        shell.shelf = shelf;
        return (
            <>
                <div data-actions>{actions}</div>
                {shelf?.panel}
                {children}
                {footer}
            </>
        );
    },
}));
const commands = vi.hoisted(() => ({ POST: vi.fn(), PUT: vi.fn() }));
vi.mock("../api/client", async (original) => {
    const actual = await original<typeof import("../api/client")>();
    return { ...actual, api: { ...actual.api, POST: commands.POST, PUT: commands.PUT } };
});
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
        shape,
        onOpen,
        onSelectionChange,
    }: {
        source: unknown;
        place?: (entry: Entry) => string;
        expectIndex?: boolean;
        tileSize: number;
        shape: string;
        onOpen: (entry: Entry) => void;
        onSelectionChange: (selection: Selection) => void;
    }) => {
        grid.source = source;
        grid.place = place;
        grid.expectIndex = expectIndex;
        grid.tileSize = tileSize;
        grid.shape = shape;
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
    TimelineViewer: ({ source, view }: { source: unknown; view: string }) => (
        <span data-timeline-viewer>{`${view}:${JSON.stringify(source)}`}</span>
    ),
}));
const timelineGrid = vi.hoisted(() => ({
    onVisibleMonth: undefined as ((month: string | undefined) => void) | undefined,
    anchor: undefined as unknown,
}));
vi.mock("../components/TimelineGrid", () => ({
    TimelineGrid: ({
        store,
        onVisibleMonth,
    }: {
        store: { anchor: unknown };
        onVisibleMonth: (month: string | undefined) => void;
    }) => {
        timelineGrid.onVisibleMonth = onVisibleMonth;
        timelineGrid.anchor = store.anchor;
        return <span data-timeline-grid />;
    },
}));

const libraries = [
    { id: "photos", name: "Photos", readonly: false },
    { id: "videos", name: "Videos", readonly: true },
];
const trips: Shelf = {
    id: "s1",
    name: "Trips",
    type: "normal",
    scope: {
        starts: [
            { libraryId: "photos", path: "/trips" },
            { libraryId: "videos", path: "/" },
        ],
        recursive: true,
        insideArchives: true,
    },
    filter: { kinds: ["image", "video"] },
    display: { wide: { view: "grid", tileSize: 5 } },
};

async function harness(href: string, prepare?: (client: QueryClient) => void, storage: Record<string, string> = {}) {
    Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
    window.localStorage.clear();
    for (const [key, value] of Object.entries(storage)) window.localStorage.setItem(key, value);
    const host = document.createElement("div");
    document.body.append(host);
    const root = createRoot(host);
    const restore = stubMatchMedia(false);
    const restoreObserver = stubResizeObserver();
    const router = await loadRouterAt(href);
    const client = router.options.context.queryClient;
    client.setQueryData(librariesQuery.queryKey, libraries);
    client.setQueryData(tagVocabularyQuery.queryKey, ["a", "b"]);
    client.setQueryData(shelvesQuery.queryKey, { shelves: [trips] });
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
            restoreObserver();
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
        expect(h.host.querySelector("[data-grid]")).not.toBeNull();
        expect(grid.tileSize).toBe(5);
        expect(h.host.querySelector("section[aria-label=Conditions]")?.textContent).toContain("Photos/trips");
    } finally {
        await h.dispose();
    }
});

it("shows a saved Shelf in the list when its Layout is the list", async () => {
    const h = await harness("/shelves/s2", (client) =>
        client.setQueryData(shelvesQuery.queryKey, {
            shelves: [{ ...trips, id: "s2", display: { wide: { view: "list" } } } satisfies Shelf],
        }),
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
        await act(async () => bar().querySelector<HTMLButtonElement>("#shelf-panel-flat")!.click());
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

it("opens an archive of a Shelf by the Shelf's setting before its folder's, in the viewer at its first image", async () => {
    commands.POST.mockReset().mockImplementation(async (path: string) =>
        path === "/entries"
            ? entryPage("videos", [testEntry("/book.zip/001.png")])
            : { data: undefined, response: new Response(null, { status: 500 }) },
    );
    const books: Shelf = { ...trips, id: "b", display: { archiveOpen: "viewer" } };
    const h = await harness("/shelves/b", (client) => {
        client.setQueryData(shelvesQuery.queryKey, { shelves: [books, { ...trips, id: "c" }] });
        seedFolderSettings(client, [{ libraryId: "videos", path: "/", display: { archiveOpen: "folder" } }]);
    });
    try {
        await act(async () => h.host.querySelector<HTMLButtonElement>("[data-archive]")!.click());
        await wait(() => expect(h.router.state.location.href).toBe("/browse/videos/book.zip?view=001.png"));
        expect(commands.POST).toHaveBeenCalledWith(
            "/entries",
            expect.objectContaining({
                body: expect.objectContaining({
                    scope: { starts: [{ libraryId: "videos", path: "/book.zip" }], recursive: false },
                    filter: { kinds: ["image", "video"] },
                }),
            }),
        );
        // A Shelf that does not set it takes the folder's setting, here to open as a folder.
        // A normal Shelf's archive that opens as a folder moves to it as a node.
        await act(async () => h.router.navigate({ href: "/shelves/c" }));
        await act(async () => h.host.querySelector<HTMLButtonElement>("[data-archive]")!.click());
        await wait(() => expect(h.router.state.location.href).toBe("/shelves/c?node=videos%2Fbook.zip"));
        expect(commands.POST).toHaveBeenCalledTimes(1);
    } finally {
        await h.dispose();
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
        await act(async () => bar().querySelector<HTMLButtonElement>("#shelf-panel-archives")!.click());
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

const ok = (data: unknown, status = 200) => ({ data, response: new Response(null, { status }) });
const failed = () => ({ error: { code: "InvalidRequest" }, response: new Response(null, { status: 400 }) });
const conditionsPanel = (host: HTMLElement) => host.querySelector("section[aria-label=Conditions]")!;
const barButton = (host: HTMLElement, label: string) =>
    [...conditionsPanel(host).querySelectorAll<HTMLButtonElement>("button")].find((item) => item.textContent === label);
const dialogButton = (label: string) =>
    [...document.querySelectorAll<HTMLButtonElement>("[role=dialog] button, [role=alertdialog] button")].find(
        (item) => item.textContent === label,
    )!;
const typeName = async (value: string) => {
    const input = document.querySelector<HTMLInputElement>('[role=dialog] input[aria-label="Name"]')!;
    await act(async () => {
        Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(input, value);
        input.dispatchEvent(new Event("input", { bubbles: true }));
    });
};
const openSettings = async (host: HTMLElement) => {
    const trigger = host.querySelector<HTMLButtonElement>('[data-actions] button[aria-label="Settings"]')!;
    await act(async () => {
        trigger.dispatchEvent(new PointerEvent("pointerdown", { bubbles: true, button: 0 }));
        trigger.click();
    });
};
const toggle = (label: string) =>
    act(async () =>
        [
            ...document.querySelectorAll<HTMLButtonElement>(
                "[role=dialog] button, [data-radix-popper-content-wrapper] button",
            ),
        ]
            .find((item) => item.textContent === label)!
            .click(),
    );
afterEach(() => {
    commands.POST.mockReset();
    commands.PUT.mockReset();
});

it("saves an Unsaved Shelf as a Shelf with its Scope, Filter, and display values, and moves to it", async () => {
    const created: Shelf = { ...trips, id: "s9", name: "Cats" };
    commands.POST.mockResolvedValue(ok(created, 201));
    const h = await harness("/search?start=photos%2Fa&q=cat&layout=list");
    try {
        await act(async () => barButton(h.host, "Save as Shelf")!.click());
        await typeName(" Cats ");
        await act(async () => dialogButton("Save as Shelf").click());
        expect(commands.POST).toHaveBeenCalledWith("/shelves", {
            body: {
                name: "Cats",
                type: "normal",
                scope: { starts: [{ libraryId: "photos", path: "/a" }], recursive: true, insideArchives: false },
                filter: { query: "cat" },
                display: { wide: { view: "list" }, narrow: { view: "list" } },
            },
        });
        await wait(() => expect(h.router.state.location.href).toBe("/shelves/s9"));
    } finally {
        await h.dispose();
    }
});

it("keeps the Unsaved Shelf when saving it fails", async () => {
    commands.POST.mockResolvedValue(failed());
    const h = await harness("/search?q=cat");
    try {
        await act(async () => barButton(h.host, "Save as Shelf")!.click());
        await typeName("Cats");
        await act(async () => dialogButton("Save as Shelf").click());
        expect(h.router.state.location.href).toBe("/search?q=cat");
        expect(document.querySelector("[role=dialog]")).not.toBeNull();
    } finally {
        await h.dispose();
    }
});

it("offers Save and Revert while a saved Shelf differs, and Revert returns to the saved values", async () => {
    const h = await harness("/shelves/s1");
    try {
        expect(barButton(h.host, "Save")).toBeUndefined();
        await act(async () => conditionsPanel(h.host).querySelector<HTMLButtonElement>("#shelf-panel-flat")!.click());
        expect(grid.source).toMatchObject({ scope: { recursive: false } });
        expect(barButton(h.host, "Save")).toBeDefined();
        await act(async () => barButton(h.host, "Revert")!.click());
        expect(grid.source).toEqual({ kind: "shelf", scope: trips.scope, filter: trips.filter });
        expect(barButton(h.host, "Save")).toBeUndefined();
    } finally {
        await h.dispose();
    }
});

it("saves a saved Shelf whole, and keeps the changes when saving fails", async () => {
    const h = await harness("/shelves/s1");
    try {
        await act(async () => conditionsPanel(h.host).querySelector<HTMLButtonElement>("#shelf-panel-flat")!.click());
        commands.PUT.mockResolvedValueOnce(failed());
        await act(async () => barButton(h.host, "Save")!.click());
        expect(barButton(h.host, "Save")).toBeDefined();
        expect(grid.source).toMatchObject({ scope: { recursive: false } });
        const saved: Shelf = { ...trips, scope: { ...trips.scope, recursive: false } };
        commands.PUT.mockResolvedValueOnce(ok(saved));
        await act(async () => barButton(h.host, "Save")!.click());
        expect(commands.PUT).toHaveBeenLastCalledWith("/shelves/{shelfId}", {
            params: { path: { shelfId: "s1" } },
            body: { name: "Trips", type: "normal", scope: saved.scope, filter: trips.filter, display: trips.display },
        });
        await wait(() => expect(barButton(h.host, "Save")).toBeUndefined());
        expect(grid.source).toMatchObject({ scope: { recursive: false } });
    } finally {
        await h.dispose();
    }
});

it("asks before leaving a saved Shelf with changes, but not when only the viewer moves", async () => {
    const h = await harness("/shelves/s1");
    try {
        await act(async () => h.router.navigate({ href: "/browse/photos" }));
        await wait(() => expect(h.router.state.location.pathname).toBe("/browse/photos"));
        await act(async () => h.router.navigate({ href: "/shelves/s1" }));
        await wait(() => expect(h.host.querySelector("section[aria-label=Conditions]")).not.toBeNull());
        await act(async () => conditionsPanel(h.host).querySelector<HTMLButtonElement>("#shelf-panel-flat")!.click());
        await act(async () => h.router.navigate({ href: "/shelves/s1?view=photos%2Fx.png" }));
        await wait(() => expect(h.router.state.location.href).toBe("/shelves/s1?view=photos%2Fx.png"));
        expect(document.querySelector("[role=alertdialog]")).toBeNull();
        void h.router.navigate({ href: "/browse/photos" });
        await wait(() =>
            expect(document.querySelector("[role=alertdialog]")?.textContent).toContain("Discard the changes"),
        );
        await act(async () => dialogButton("Keep editing").click());
        await wait(() => expect(document.querySelector("[role=alertdialog]")).toBeNull());
        expect(h.router.state.location.pathname).toBe("/shelves/s1");
        expect(barButton(h.host, "Save")).toBeDefined();
        void h.router.navigate({ href: "/browse/photos" });
        await wait(() => expect(document.querySelector("[role=alertdialog]")).not.toBeNull());
        await act(async () => dialogButton("Discard").click());
        await wait(() => expect(h.router.state.location.pathname).toBe("/browse/photos"));
    } finally {
        await h.dispose();
    }
});

it("asks before reloading or closing only while a saved Shelf has changes", async () => {
    const h = await harness("/shelves/s1");
    const unload = () => {
        const event = new Event("beforeunload", { cancelable: true });
        window.dispatchEvent(event);
        return event.defaultPrevented;
    };
    try {
        expect(unload()).toBe(false);
        await act(async () => conditionsPanel(h.host).querySelector<HTMLButtonElement>("#shelf-panel-flat")!.click());
        expect(unload()).toBe(true);
        await act(async () => barButton(h.host, "Revert")!.click());
        expect(unload()).toBe(false);
    } finally {
        await h.dispose();
    }
});

it("shows a saved Shelf's own values in the settings menu and makes its changes the Shelf's changes to save", async () => {
    const h = await harness("/shelves/s1", (client) =>
        client.setQueryData(shelvesQuery.queryKey, {
            shelves: [{ ...trips, display: { wide: { view: "grid", tileSize: 5 } } } satisfies Shelf],
        }),
    );
    try {
        await openSettings(h.host);
        expect(document.querySelector('[role="slider"]')?.getAttribute("aria-valuenow")).toBe("5");
        await toggle("Fit");
        expect(grid.shape).toBe("fit");
        expect(barButton(h.host, "Save")).toBeDefined();
        commands.PUT.mockResolvedValue(ok(trips));
        await act(async () => barButton(h.host, "Save")!.click());
        expect(commands.PUT.mock.calls[0]?.[1].body.display).toEqual({
            wide: { view: "grid", tileSize: 5, thumbnailShape: "fit" },
        });
    } finally {
        await h.dispose();
    }
});

it("puts an Unsaved Shelf's Layout in its URL and keeps its other display values for the tab", async () => {
    const h = await harness("/search?q=cat");
    try {
        await openSettings(h.host);
        await toggle("Fit");
        expect(grid.shape).toBe("fit");
        await toggle("List");
        await wait(() => expect(h.router.state.location.href).toBe("/search?q=cat&layout=list"));
        expect(h.host.querySelector("[data-list]")).not.toBeNull();
        await act(async () => h.router.navigate({ href: "/search?q=dog" }));
        await wait(() => expect(h.host.querySelector("[data-grid]")).not.toBeNull());
        expect(grid.shape).toBe("fit");
    } finally {
        await h.dispose();
    }
});

it("unfolds the panel and focuses the terms when an Unsaved Shelf with conditions moves to one with none", async () => {
    const h = await harness("/search?q=cat", undefined, { "pxna.conditionsFolded": "true" });
    try {
        expect(conditionsPanel(h.host).querySelector('input[type="search"]')).toBeNull();
        expect(shell.shelf?.entering).toBe(false);
        await act(async () => h.router.navigate({ href: "/search" }));
        await wait(() => expect(conditionsPanel(h.host).querySelector('input[type="search"]')).not.toBeNull());
        expect(document.activeElement).toBe(conditionsPanel(h.host).querySelector('input[type="search"]'));
        expect(shell.shelf?.entering).toBe(true);
        expect(h.host.textContent).toContain("Enter a search term, or choose a rating, a tag, or a kind.");
        // The choice saved for the device is left as it was.
        expect(window.localStorage.getItem("pxna.conditionsFolded")).toBe("true");
    } finally {
        await h.dispose();
    }
});

it("marks an Unsaved Shelf for the Shelf list, and a saved Shelf for the Shelf tab to remember", async () => {
    let h = await harness("/search?q=cat");
    try {
        expect(shell.shelf?.unsaved).toBe(true);
    } finally {
        await h.dispose();
    }
    h = await harness("/shelves/s1");
    try {
        expect(shell.shelf?.unsaved).toBe(false);
        expect(window.localStorage.getItem("pxna.lastShelf")).toBe('{"id":"s1"}');
    } finally {
        await h.dispose();
    }
});

const timelineShelf: Shelf = {
    ...trips,
    id: "t1",
    name: "Timeline",
    type: "timeline",
    display: {},
};

it("shows a timeline Shelf in the timeline Layout by its type, and a normal Shelf of the same kinds in the grid", async () => {
    const h = await harness("/shelves/t1?view=photos%2Fa.png", (client) =>
        client.setQueryData(shelvesQuery.queryKey, {
            shelves: [timelineShelf, { ...timelineShelf, id: "t2", type: "normal" }],
        }),
    );
    try {
        expect(h.host.querySelector("[data-timeline-grid]")).not.toBeNull();
        expect(h.host.querySelector("[data-grid]")).toBeNull();
        expect(h.host.querySelector("[data-timeline-viewer]")?.textContent).toContain("photos/a.png");
        expect(h.host.querySelector('[data-actions] button[aria-label="Refresh now"]')).not.toBeNull();
        await act(async () => h.router.navigate({ href: "/shelves/t2" }));
        await wait(() => expect(h.host.querySelector("[data-grid]")).not.toBeNull());
        expect(h.host.querySelector("[data-timeline-grid]")).toBeNull();
    } finally {
        await h.dispose();
    }
});

it("writes the month being viewed into the URL without pushing onto history", async () => {
    const h = await harness("/shelves/t1?month=2024-05", (client) =>
        client.setQueryData(shelvesQuery.queryKey, { shelves: [timelineShelf] }),
    );
    try {
        const length = h.router.history.length;
        await act(async () => timelineGrid.onVisibleMonth?.("2024-03"));
        await wait(() => expect(h.router.state.location.href).toBe("/shelves/t1?month=2024-03"));
        expect(h.router.history.length).toBe(length);
    } finally {
        await h.dispose();
    }
});

it("rereads from the month in the URL when going back after choosing a month", async () => {
    const h = await harness("/shelves/t1?month=2025-02", (client) =>
        client.setQueryData(shelvesQuery.queryKey, { shelves: [timelineShelf] }),
    );
    try {
        expect(timelineGrid.anchor).toMatchObject({ kind: "month", month: "2025-02" });
        await act(async () => shell.shelf?.months?.onSelectMonth("2024-05"));
        await wait(() => expect(h.router.state.location.href).toBe("/shelves/t1?month=2024-05"));
        expect(timelineGrid.anchor).toMatchObject({ kind: "month", month: "2024-05" });
        h.router.history.back();
        await wait(() => expect(h.router.state.location.href).toBe("/shelves/t1?month=2025-02"));
        await wait(() => expect(timelineGrid.anchor).toMatchObject({ kind: "month", month: "2025-02" }));
        // The month written while scrolling does not move the range.
        await act(async () => timelineGrid.onVisibleMonth?.("2024-11"));
        await wait(() => expect(h.router.state.location.href).toBe("/shelves/t1?month=2024-11"));
        expect(timelineGrid.anchor).toMatchObject({ kind: "month", month: "2025-02" });
    } finally {
        await h.dispose();
    }
});

it("shows aggregation in the Libraries of the starts, and starts it from Refresh now", async () => {
    commands.POST.mockResolvedValue(ok({ operations: [] }));
    const h = await harness("/search?start=photos&kind=image&layout=timeline", (client) =>
        client.setQueryData(timelineStatusQuery(["photos"]).queryKey, [
            { libraryId: "photos", running: true, processedFiles: 12 },
        ] as never),
    );
    try {
        expect(h.host.querySelector("[data-timeline-grid]")).not.toBeNull();
        expect(h.host.textContent).toContain("Aggregating… 12 files processed.");
        await act(async () =>
            h.host.querySelector<HTMLButtonElement>('[data-actions] button[aria-label="Refresh now"]')!.click(),
        );
        expect(commands.POST).toHaveBeenCalledWith("/timeline/scans", { body: { libraryIds: ["photos"] } });
    } finally {
        await h.dispose();
    }
});

const radio = (value: string) => document.querySelector<HTMLElement>(`[role="radio"][value="${value}"]`) as HTMLElement;

it("lists from a node with the Shelf's other conditions, and the tree highlights it", async () => {
    const withExcludes: Shelf = {
        ...trips,
        scope: { ...trips.scope, excludes: [{ libraryId: "photos", path: "/old" }] },
    };
    const h = await harness("/shelves/s1?node=photos%2Ftrips%2Fa", (client) =>
        client.setQueryData(shelvesQuery.queryKey, { shelves: [withExcludes] }),
    );
    try {
        expect(grid.source).toEqual({
            kind: "shelf",
            scope: { ...withExcludes.scope, starts: [{ libraryId: "photos", path: "/trips/a" }] },
            filter: trips.filter,
        });
        expect(shell.shelf?.nodes).toMatchObject({
            starts: trips.scope.starts,
            excludes: [{ libraryId: "photos", path: "/old" }],
            node: { libraryId: "photos", path: "/trips/a" },
        });
        // The Shelf's row lists every start again.
        await act(async () => h.router.navigate({ href: "/shelves/s1" }));
        await wait(() =>
            expect(grid.source).toEqual({ kind: "shelf", scope: withExcludes.scope, filter: trips.filter }),
        );
        expect(shell.shelf?.nodes?.node).toBeUndefined();
    } finally {
        await h.dispose();
    }
});

it("pushes a pressed node onto history, and keeps the changes while moving between nodes", async () => {
    const h = await harness("/shelves/s1");
    try {
        await act(async () =>
            (conditionsPanel(h.host).querySelector<HTMLButtonElement>("#shelf-panel-flat") as HTMLElement).click(),
        );
        const length = h.router.history.length;
        await act(async () => shell.shelf?.nodes?.onSelect({ libraryId: "videos", path: "/a b" }));
        await wait(() => expect(h.router.state.location.href).toBe("/shelves/s1?node=videos%2Fa+b"));
        expect(h.router.history.length).toBe(length + 1);
        expect(document.querySelector("[role=alertdialog]")).toBeNull();
        expect(barButton(h.host, "Save")).toBeDefined();
        expect(grid.source).toMatchObject({
            scope: { starts: [{ libraryId: "videos", path: "/a b" }], recursive: false },
        });
    } finally {
        await h.dispose();
    }
});

it("moves to a folder or an archive opened in the listing of a normal Shelf as a node", async () => {
    const h = await harness("/shelves/s1");
    try {
        await act(async () => (h.host.querySelector<HTMLButtonElement>("[data-folder]") as HTMLElement).click());
        await wait(() => expect(h.router.state.location.href).toBe("/shelves/s1?node=photos%2Fvideos%2Fsub"));
        await act(async () => (h.host.querySelector<HTMLButtonElement>("[data-archive]") as HTMLElement).click());
        await wait(() => expect(h.router.state.location.href).toBe("/shelves/s1?node=videos%2Fbook.zip"));
    } finally {
        await h.dispose();
    }
});

it("has no tree and no node in a timeline Shelf", async () => {
    const h = await harness("/shelves/t1?node=photos%2Fa", (client) =>
        client.setQueryData(shelvesQuery.queryKey, { shelves: [timelineShelf] }),
    );
    try {
        expect(shell.shelf?.nodes).toBeUndefined();
        expect(h.host.querySelector("[data-timeline-grid]")).not.toBeNull();
        expect(shell.shelf?.months).toBeDefined();
    } finally {
        await h.dispose();
    }
});

it("changes the Shelf type in the draft, narrowing the kinds of a timeline Shelf, and saves it with the Shelf", async () => {
    const mixed: Shelf = { ...trips, filter: { kinds: ["folder", "image"] } };
    const h = await harness("/shelves/s1?node=photos%2Ftrips", (client) =>
        client.setQueryData(shelvesQuery.queryKey, { shelves: [mixed] }),
    );
    try {
        expect(radio("normal").getAttribute("aria-checked")).toBe("true");
        await act(async () => radio("timeline").click());
        expect(radio("timeline").getAttribute("aria-checked")).toBe("true");
        expect(barButton(h.host, "Save")).toBeDefined();
        await wait(() => expect(h.host.querySelector("[data-timeline-grid]")).not.toBeNull());
        // A timeline Shelf leaves its node.
        await wait(() => expect(h.router.state.location.href).toBe("/shelves/s1"));
        commands.PUT.mockResolvedValue(ok({ ...mixed, type: "timeline" }));
        await act(async () => (barButton(h.host, "Save") as HTMLElement).click());
        expect(commands.PUT.mock.calls.at(-1)?.[1].body).toMatchObject({
            type: "timeline",
            filter: { kinds: ["image"] },
        });
    } finally {
        await h.dispose();
    }
    const none = await harness("/shelves/s1", (client) =>
        client.setQueryData(shelvesQuery.queryKey, { shelves: [{ ...trips, filter: {} }] }),
    );
    try {
        await act(async () => radio("timeline").click());
        expect(none.host.querySelector("[data-timeline-grid]")).not.toBeNull();
        commands.PUT.mockResolvedValue(ok(trips));
        await act(async () => (barButton(none.host, "Save") as HTMLElement).click());
        expect(commands.PUT.mock.calls.at(-1)?.[1].body.filter).toEqual({ kinds: ["image", "video"] });
        // Back to normal keeps the kinds and the saved Layout.
        await act(async () => radio("normal").click());
        expect(none.host.querySelector("[data-grid]")).not.toBeNull();
    } finally {
        await none.dispose();
    }
});

it("adds a folder to the draft's excluded places from a menu, once, and leaves it out of the listing", async () => {
    const h = await harness("/shelves/s1");
    try {
        const ignore = shell.shelf?.nodes?.ignore;
        expect(ignore).toBeDefined();
        await act(async () => ignore?.({ libraryId: "photos", path: "/trips/old" }));
        expect(grid.source).toMatchObject({ scope: { excludes: [{ libraryId: "photos", path: "/trips/old" }] } });
        expect(barButton(h.host, "Save")).toBeDefined();
        await act(async () => shell.shelf?.nodes?.ignore?.({ libraryId: "photos", path: "/trips/old" }));
        expect(grid.source).toMatchObject({ scope: { excludes: [{ libraryId: "photos", path: "/trips/old" }] } });
        commands.PUT.mockResolvedValue(ok(trips));
        await act(async () => (barButton(h.host, "Save") as HTMLElement).click());
        expect(commands.PUT.mock.calls.at(-1)?.[1].body.scope.excludes).toEqual([
            { libraryId: "photos", path: "/trips/old" },
        ]);
        // The ignore list in the panel changes it too.
        await act(async () => barButton(h.host, "Revert")?.click());
    } finally {
        await h.dispose();
    }
});

it("opens a Shelf just created with its conditions panel unfolded, once", async () => {
    requestPanelUnfold("s1");
    const h = await harness("/shelves/s1");
    try {
        expect(shell.shelf?.entering).toBe(true);
    } finally {
        await h.dispose();
    }
    const again = await harness("/shelves/s1");
    try {
        expect(shell.shelf?.entering).toBe(false);
    } finally {
        await again.dispose();
    }
});

it("saves an Unsaved Shelf of the timeline Layout as a timeline Shelf without a Layout value", async () => {
    commands.POST.mockResolvedValue(ok({ ...trips, id: "s8", type: "timeline" }, 201));
    const h = await harness("/search?start=photos&kind=image&layout=timeline");
    try {
        expect(h.host.querySelector("[data-timeline-grid]")).not.toBeNull();
        expect(radio("timeline").getAttribute("aria-checked")).toBe("true");
        await act(async () => (barButton(h.host, "Save as Shelf") as HTMLElement).click());
        await typeName("T");
        await act(async () => dialogButton("Save as Shelf").click());
        const created = commands.POST.mock.calls.find(([path]) => path === "/shelves");
        expect(created?.[1].body).toMatchObject({ type: "timeline", display: {} });
    } finally {
        await h.dispose();
    }
});

it("writes the type of an Unsaved Shelf into its URL as the timeline Layout, narrowing the kinds", async () => {
    const h = await harness("/search?start=photos&kind=folder&kind=image&layout=list");
    try {
        await act(async () => radio("timeline").click());
        await wait(() => expect(h.router.state.location.href).toBe("/search?start=photos&kind=image&layout=timeline"));
        await act(async () => radio("normal").click());
        await wait(() => expect(h.router.state.location.href).toBe("/search?start=photos&kind=image"));
    } finally {
        await h.dispose();
    }
});

it("treats a change of the Shelf type alone as a change: Save and Revert appear, Revert undoes it, and leaving asks first", async () => {
    // The kinds of a timeline Shelf are already images and videos, so only the type differs.
    const h = await harness("/shelves/t1", (client) =>
        client.setQueryData(shelvesQuery.queryKey, { shelves: [timelineShelf] }),
    );
    try {
        expect(barButton(h.host, "Save")).toBeUndefined();
        await act(async () => radio("normal").click());
        expect(barButton(h.host, "Save")).toBeDefined();
        expect(barButton(h.host, "Revert")).toBeDefined();
        await act(async () => (barButton(h.host, "Revert") as HTMLElement).click());
        expect(barButton(h.host, "Save")).toBeUndefined();
        expect(radio("timeline").getAttribute("aria-checked")).toBe("true");

        await act(async () => radio("normal").click());
        void h.router.navigate({ href: "/browse/photos" });
        await wait(() => expect(document.querySelector("[role=alertdialog]")).not.toBeNull());
        await act(async () => dialogButton("Keep editing").click());
        expect(h.router.state.location.pathname).toBe("/shelves/t1");

        commands.PUT.mockResolvedValue(ok({ ...timelineShelf, type: "normal" }));
        await act(async () => (barButton(h.host, "Save") as HTMLElement).click());
        expect(commands.PUT.mock.calls.at(-1)?.[1].body).toMatchObject({ type: "normal" });
        await wait(() => expect(barButton(h.host, "Save")).toBeUndefined());
        expect(radio("normal").getAttribute("aria-checked")).toBe("true");
    } finally {
        await h.dispose();
    }
});
