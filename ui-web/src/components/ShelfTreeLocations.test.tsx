// @vitest-environment jsdom
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { act } from "react";
import { createRoot } from "react-dom/client";
import { expect, it, vi } from "vitest";
import { ENTRY_MIME, endEntryDrag } from "../library/dnd";
import { TransferContext } from "../library/transfer";
import { entryPage } from "../testing/entryPages";
import { stubMatchMedia, stubResizeObserver } from "../testing/preferences";
import { ShelfTree } from "./ShelfTree";

// The tree under a Shelf's row is drawn through `ShelfTree`, whose locations are rows of their own: `Tree.test.tsx` draws `Tree` with Library roots and cannot meet what a location lacks.
const { get, list, post, navigate } = vi.hoisted(() => ({
    get: vi.fn(),
    list: vi.fn(),
    post: vi.fn(),
    navigate: vi.fn(),
}));
vi.mock("../api/client", async (original) => {
    const { FULL_LISTING_CAPABILITIES } = await import("../testing/entryPages");
    return {
        ...(await original<typeof import("../api/client")>()),
        api: {
            GET: (route: string, options?: unknown) =>
                route === "/capabilities" ? Promise.resolve(FULL_LISTING_CAPABILITIES) : get(route, options),
            POST: (route: string, options: unknown) => (route === "/entries" ? list(options) : post(route, options)),
        },
    };
});
vi.mock("@tanstack/react-router", () => ({ useNavigate: () => navigate }));
vi.mock("@tanstack/react-virtual", async () => {
    const { useState } = await import("react");
    return {
        defaultRangeExtractor: ({ startIndex, endIndex }: { startIndex: number; endIndex: number }) =>
            Array.from({ length: endIndex - startIndex + 1 }, (_, i) => startIndex + i),
        useVirtualizer: (options: {
            count: number;
            estimateSize(index: number): number;
            rangeExtractor(range: { startIndex: number; endIndex: number }): number[];
        }) => {
            const [first] = useState(0);
            return {
                scrollOffset: first * 32,
                scrollRect: { height: 600, width: 224 },
                measure: () => {},
                scrollToIndex: () => {},
                getTotalSize: () => options.count * 32,
                getVirtualItems: () =>
                    options
                        .rangeExtractor({ startIndex: first, endIndex: Math.min(first + 20, options.count - 1) })
                        .map((index) => ({
                            index,
                            key: index,
                            start: index * 32,
                            size: options.estimateSize(index),
                            end: index * 32 + options.estimateSize(index),
                        })),
            };
        },
    };
});

const response = (data: unknown, status = 200) => ({ data, response: new Response(null, { status }) });
/// What each path of each Library is, as the Library lists it: a folder, an archive file, and whether it is read-only itself.
const entries: Record<string, { kind: "folder" | "file"; archive?: boolean; readonly: boolean }> = {
    "ops:/work": { kind: "folder", readonly: false },
    "ops:/locked": { kind: "folder", readonly: true },
    "ops:/pack.zip": { kind: "file", archive: true, readonly: false },
    "ro:/dir": { kind: "folder", readonly: false },
};
const locations = ["w2:/", "ops:/work", "ops:/locked", "ops:/pack.zip", "ro2:/", "ro:/dir"].map((place) => {
    const [libraryId, path] = place.split(":") as [string, string];
    return { libraryId, path };
});
const names = ["W2", "Ops/work", "Ops/locked", "Ops/pack.zip", "Ro2", "Ro/dir"];

async function wait(assertion: () => void) {
    await vi.waitFor(async () => {
        await act(async () => {
            await Promise.resolve();
        });
        assertion();
    });
}
async function harness() {
    Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
    get.mockImplementation(
        async (
            route: string,
            options: { params: { path: { libraryId: string }; query: { path: string; view?: string } } },
        ) => {
            if (route === "/libraries")
                return response({
                    libraries: [
                        { id: "ops", name: "Ops", readonly: false },
                        { id: "ro", name: "Ro", readonly: true },
                        { id: "w2", name: "W2", readonly: false },
                        { id: "ro2", name: "Ro2", readonly: true },
                    ],
                });
            if (!route.endsWith("/metadata")) throw new Error(route);
            const { libraryId } = options.params.path;
            const { path, view } = options.params.query;
            const known = entries[`${libraryId}:${path}`];
            if (!known)
                return response({ entry: { path, name: "", kind: "folder", metadata: { size: 0, readonly: false } } });
            // The root of an archive is read as a folder and cannot be changed.
            const readonly = known.readonly || (known.archive === true && view === "folder");
            return response({
                entry: {
                    path,
                    name: path.split("/").at(-1),
                    kind: known.kind === "folder" || view === "folder" ? "folder" : "file",
                    ...(known.archive ? { file: { archive: true } } : {}),
                    metadata: { size: 0, readonly },
                },
            });
        },
    );
    list.mockImplementation(async (options) => {
        const [{ libraryId }] = options.body.scope.locations;
        return entryPage(libraryId, [], { totalCount: 0 });
    });
    post.mockResolvedValue(response({ operation: { status: "succeeded", failedEntries: [] } }, 202));
    const media = stubMatchMedia(false);
    const restoreResize = stubResizeObserver();
    const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
    const transfer = {
        busy: false,
        canPaste: true,
        paste: vi.fn().mockResolvedValue(undefined),
        transfer: vi.fn().mockResolvedValue(undefined),
    };
    const host = document.createElement("div");
    document.body.append(host);
    const root = createRoot(host);
    await act(async () =>
        root.render(
            <QueryClientProvider client={client}>
                <TransferContext.Provider value={transfer}>
                    <ShelfTree locations={locations} excludes={[]} node={undefined} onSelect={vi.fn()} ignore={vi.fn()} />
                </TransferContext.Provider>
            </QueryClientProvider>,
        ),
    );
    const item = (name: string) =>
        [...host.querySelectorAll<HTMLElement>('[role="treeitem"]')].find(
            (row) => row.textContent?.replace(/[▾▸]/g, "") === name,
        ) as HTMLElement;
    await wait(() => expect(item("Ops/pack.zip")).toBeDefined());
    await wait(() => expect(item("Ro/dir")).toBeDefined());
    // The reads of the locations' own state are in before anything is tried.
    await wait(() => expect(client.isFetching()).toBe(0));
    return {
        transfer,
        item,
        dispose: async () => {
            await act(async () => root.unmount());
            host.remove();
            client.clear();
            media();
            restoreResize();
            for (const mock of [get, list, post, navigate]) mock.mockReset();
            endEntryDrag();
        },
    };
}
/// The Library the dragged Entry is of, which a drop accepts only into a folder of the same Library.
const libraryOf = (name: string) => name.split("/")[0]?.toLowerCase() ?? "";
const drop = (row: HTMLElement, library: string, altKey = false) =>
    act(async () => {
        const event = new Event("drop", { bubbles: true, cancelable: true });
        Object.assign(event, {
            dataTransfer: {
                types: [ENTRY_MIME],
                dropEffect: "none",
                getData: () => JSON.stringify({ libraryId: library, entries: [{ path: "/photo.png", folder: false }] }),
            },
            altKey,
            relatedTarget: null,
        });
        row.dispatchEvent(event);
    });
const menuOf = async (row: HTMLElement) => {
    await act(async () => row.dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, button: 2 })));
    await wait(() => expect(document.querySelectorAll('[role="menuitem"]').length).toBeGreaterThan(0));
    // The folder's own metadata is asked for once the menu is open.
    await wait(() => expect(get.mock.calls.length).toBeGreaterThan(0));
    await act(async () => {
        await new Promise((resolve) => setTimeout(resolve, 30));
    });
    const state = Object.fromEntries(
        [...document.querySelectorAll<HTMLElement>('[role="menuitem"]')].map((item) => [
            item.textContent,
            item.getAttribute("aria-disabled") !== "true",
        ]),
    );
    await act(async () => document.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true })));
    return state;
};

// What each location allows: a drop and the four menu items that change a folder.
const cases: [string, { drop: boolean; create: boolean; paste: boolean; rename: boolean; delete: boolean }][] = [
    ["W2", { drop: true, create: true, paste: true, rename: false, delete: false }],
    ["Ops/work", { drop: true, create: true, paste: true, rename: true, delete: true }],
    ["Ops/locked", { drop: false, create: false, paste: false, rename: false, delete: false }],
    ["Ops/pack.zip", { drop: false, create: false, paste: false, rename: true, delete: true }],
    ["Ro2", { drop: false, create: false, paste: false, rename: false, delete: false }],
    ["Ro/dir", { drop: false, create: false, paste: false, rename: false, delete: false }],
];
it.each(cases)(
    "treats the location %s as its Library, its folder, and its kind say, for a drop and for the menu",
    async (name, expected) => {
        expect(names).toContain(name);
        const h = await harness();
        try {
            await drop(h.item(name), libraryOf(name));
            expect(h.transfer.transfer).toHaveBeenCalledTimes(expected.drop ? 1 : 0);
            if (expected.drop)
                expect(h.transfer.transfer).toHaveBeenLastCalledWith(
                    expect.objectContaining({ mode: "cut" }),
                    expect.objectContaining({ libraryId: libraryOf(name) }),
                );
            await drop(h.item(name), libraryOf(name), true);
            expect(h.transfer.transfer).toHaveBeenCalledTimes(expected.drop ? 2 : 0);
            const menu = await menuOf(h.item(name));
            // The items that change a folder are shown, disabled where the location cannot be changed, as the Library tree's menu shows them.
            expect(menu).toHaveProperty("New folder");
            expect(menu).toHaveProperty("Paste");
            expect(menu["New folder"]).toBe(expected.create);
            expect(menu.Paste).toBe(expected.paste);
            // A Library's root has neither Rename nor Delete.
            if (name === "W2" || name === "Ro2") {
                expect(menu.Rename).toBeUndefined();
                expect(menu.Delete).toBeUndefined();
            } else {
                expect(menu).toHaveProperty("Rename");
                expect(menu).toHaveProperty("Delete");
                expect(menu.Rename).toBe(expected.rename);
                expect(menu.Delete).toBe(expected.delete);
            }
        } finally {
            await h.dispose();
        }
    },
);

/// Opens the menu of a location and chooses an item, as the owner does.
async function choose(row: HTMLElement, label: string) {
    await act(async () => row.dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, button: 2 })));
    await wait(() => expect(document.querySelectorAll('[role="menuitem"]').length).toBeGreaterThan(0));
    // The location's own folder is asked for once its menu is open, and the items are enabled when it answers.
    await act(async () => {
        await new Promise((resolve) => setTimeout(resolve, 30));
    });
    const item = [...document.querySelectorAll<HTMLElement>('[role="menuitem"]')].find(
        (candidate) => candidate.textContent === label,
    );
    await act(async () => item?.click());
}
async function typeName(value: string) {
    await wait(() => expect(document.querySelector('input[aria-label="Name"]')).not.toBeNull());
    const input = document.querySelector<HTMLInputElement>('input[aria-label="Name"]');
    await act(async () => {
        Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")?.set?.call(input, value);
        input?.dispatchEvent(new Event("input", { bubbles: true }));
    });
    await act(async () => document.querySelector<HTMLButtonElement>('[role="dialog"] button[type="submit"]')?.click());
}
const confirmDelete = () =>
    act(async () =>
        [...document.querySelectorAll<HTMLButtonElement>('[role="alertdialog"] button')]
            .find((button) => button.textContent === "Delete")
            ?.click(),
    );
const requests = (route: string) => post.mock.calls.filter(([called]) => called === route);

// Each enabled item acts on the location itself, in its Library, and an archive location's rename and delete act on its file.
const operations: [string, string, string, "file" | "folder"][] = [
    ["W2", "w2", "/", "folder"],
    ["Ops/work", "ops", "/work", "folder"],
    ["Ops/pack.zip", "ops", "/pack.zip", "file"],
];
it.each(operations)(
    "sends what the menu of the location %s does to the location itself",
    async (name, library, path, face) => {
        const h = await harness();
        try {
            const root = path === "/";
            const parent = path.slice(0, path.lastIndexOf("/")) || "/";
            if (face === "folder") {
                await choose(h.item(name), "New folder");
                await typeName("made");
                await wait(() => expect(requests("/libraries/{libraryId}/entries/folders")).toHaveLength(1));
                expect(requests("/libraries/{libraryId}/entries/folders")[0]?.[1]).toEqual({
                    params: { path: { libraryId: library } },
                    body: { path: `${root ? "" : path}/made`, createParents: false },
                });
                await choose(h.item(name), "Paste");
                expect(h.transfer.paste).toHaveBeenLastCalledWith({ libraryId: library, path });
            } else {
                // An archive cannot take a folder or a paste, so choosing them sends nothing.
                await choose(h.item(name), "New folder");
                await choose(h.item(name), "Paste");
                expect(requests("/libraries/{libraryId}/entries/folders")).toHaveLength(0);
                expect(h.transfer.paste).not.toHaveBeenCalled();
                expect(document.querySelector('[role="dialog"]')).toBeNull();
            }
            if (!root) {
                post.mockImplementation(async (route: string, options: { body: { sources?: { path: string }[] } }) => {
                    if (route === "/entries/move")
                        return response(
                            {
                                operation: {
                                    status: "succeeded",
                                    failedEntries: [],
                                    resultEntries: [{ path: options.body.sources?.[0]?.path ?? "" }],
                                },
                            },
                            202,
                        );
                    return response({ operation: { status: "succeeded", failedEntries: [] }, entry: {} }, 202);
                });
                await choose(h.item(name), "Rename");
                await typeName("renamed");
                await wait(() => expect(requests("/entries/move")).toHaveLength(1));
                expect(requests("/entries/move")[0]?.[1]).toEqual({
                    body: {
                        sources: [{ libraryId: library, path, view: face }],
                        destination: { libraryId: library, path: `${parent === "/" ? "" : parent}/renamed` },
                    },
                });
                await choose(h.item(name), "Delete");
                await confirmDelete();
                await wait(() => expect(requests("/entries/delete")).toHaveLength(1));
                expect(requests("/entries/delete")[0]?.[1]).toEqual({
                    body: { targets: [{ libraryId: library, path, view: face }], recursive: true },
                });
            }
        } finally {
            await h.dispose();
        }
    },
);

it.each(["Ops/locked", "Ro2", "Ro/dir"])(
    "sends nothing for the disabled items of the read-only location %s",
    async (name) => {
        const h = await harness();
        try {
            for (const label of ["New folder", "Paste", "Rename", "Delete"]) await choose(h.item(name), label);
            expect(post).not.toHaveBeenCalled();
            expect(h.transfer.paste).not.toHaveBeenCalled();
            expect(document.querySelector('[role="dialog"], [role="alertdialog"]')).toBeNull();
        } finally {
            await h.dispose();
        }
    },
);
