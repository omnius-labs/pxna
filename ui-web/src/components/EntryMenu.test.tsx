// @vitest-environment jsdom
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { act } from "react";
import { createRoot } from "react-dom/client";
import { expect, it, vi } from "vitest";
import { actionAvailability, EntryActionContext, type EntryActionState } from "../library/actionContext";
import { ENTRY_MIME, endEntryDrag } from "../library/dnd";
import { TransferContext } from "../library/transfer";
import { testEntry } from "../testing/entries";
import { EntryMenu, EntryToolbar } from "./EntryMenu";

/// The value of a lookup that the test knows succeeds.
function need<T>(value: T | null | undefined): T {
    if (value === null || value === undefined) throw new Error("expected a value");
    return value;
}

const navigate = vi.hoisted(() => vi.fn());
vi.mock("@tanstack/react-router", () => ({ useNavigate: () => navigate }));
const requestSearchBar = vi.hoisted(() => vi.fn());
vi.mock("../library/useSearchBar", async (original) => ({
    ...(await original<typeof import("../library/useSearchBar")>()),
    requestSearchBar,
}));
// The submenu itself is checked by its own tests; here it only shows which start it was given.
vi.mock("./ShelfMenu", () => ({
    AddToShelfSubmenu: ({ start }: { start: { libraryId: string; path: string } }) => (
        <div role="menuitem" tabIndex={-1} data-start={`${start.libraryId}:${start.path}`}>
            Add to Shelf…
        </div>
    ),
}));

const state = (): EntryActionState => ({
    libraryId: "ops",
    libraryReadonly: false,
    narrow: false,
    canCreate: true,
    selection: { items: new Map(), anchor: undefined },
    setSelection: vi.fn(),
    create: vi.fn(),
    finish: vi.fn(),
});
it("選択と readonly で操作を制限", () => {
    const actions = { ...state(), rename: vi.fn(), delete: vi.fn() };
    expect(actionAvailability(actions)).toEqual({ create: true, rename: false, delete: false, download: false });
    actions.selection.items = new Map([["/a", { size: 1, folder: false, readonly: false, entry: testEntry("/a") }]]);
    expect(actionAvailability(actions).rename).toBe(true);
    actions.libraryReadonly = true;
    expect(actionAvailability(actions).delete).toBe(false);
    actions.libraryReadonly = false;
    actions.selection.items = new Map([["/a", { size: 1, folder: false, readonly: true, entry: testEntry("/a") }]]);
    expect(actionAvailability(actions).rename).toBe(false);
});
it("狭い画面でメニューと操作ボタンを出さず、右クリックで単独選択", async () => {
    Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
    const host = document.createElement("div");
    document.body.append(host);
    const root = createRoot(host);
    const actions = state();
    const entry = { path: "/a", name: "a", kind: "file" as const, metadata: { size: 1, readonly: false } };
    const render = async (narrow: boolean) => {
        await act(async () =>
            root.render(
                <EntryActionContext.Provider value={{ ...actions, narrow }}>
                    <EntryMenu entry={entry}>
                        <span>entry</span>
                    </EntryMenu>
                    <EntryToolbar />
                </EntryActionContext.Provider>,
            ),
        );
    };
    try {
        await render(true);
        expect(host.querySelector("button")).toBeNull();
        await render(false);
        await act(async () =>
            host
                .querySelector('[data-slot="context-menu-trigger"]')!
                .dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, button: 2 })),
        );
        expect(actions.setSelection).toHaveBeenCalledWith({
            items: new Map([["/a", { size: 1, folder: false, readonly: false, entry }]]),
            anchor: undefined,
        });
        // 値が持つ Entry は、渡した Entry と同じ参照である。
        const selected = vi.mocked(actions.setSelection).mock.calls[0]?.[0].items.get("/a");
        expect(selected?.entry).toBe(entry);
    } finally {
        await act(async () => root.unmount());
        host.remove();
    }
});
it("ドラッグの開始が作る単独の選択も、その Entry と同じ参照を持つ", async () => {
    Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
    const host = document.createElement("div");
    document.body.append(host);
    const root = createRoot(host);
    const actions = state();
    const entry = testEntry("/a");
    try {
        await act(async () =>
            root.render(
                <EntryActionContext.Provider value={actions}>
                    <EntryMenu entry={entry}>
                        <span>entry</span>
                    </EntryMenu>
                </EntryActionContext.Provider>,
            ),
        );
        const dragStart = new Event("dragstart", { bubbles: true, cancelable: true });
        Object.defineProperty(dragStart, "dataTransfer", { value: { setData: vi.fn(), effectAllowed: "none" } });
        await act(async () => host.querySelector('[data-slot="context-menu-trigger"]')?.dispatchEvent(dragStart));
        const selected = vi.mocked(actions.setSelection).mock.calls[0]?.[0].items.get("/a");
        expect(selected?.entry).toBe(entry);
    } finally {
        await act(async () => root.unmount());
        host.remove();
    }
});
it("ファイルのメニューとツールバーに download 属性付きリンクを出す", async () => {
    Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
    const host = document.createElement("div");
    document.body.append(host);
    const root = createRoot(host);
    const actions = { ...state(), downloadHref: "/api/v1/libraries/ops/entries/content?path=%2Fa" };
    actions.selection.items = new Map([["/a", { size: 1, folder: false, readonly: true, entry: testEntry("/a") }]]);
    try {
        await act(async () =>
            root.render(
                <EntryActionContext.Provider value={actions}>
                    <EntryMenu>
                        <span>file</span>
                    </EntryMenu>
                    <EntryToolbar />
                </EntryActionContext.Provider>,
            ),
        );
        expect(host.querySelector("a[download]")?.getAttribute("href")).toBe(actions.downloadHref);
        await act(async () =>
            host
                .querySelector('[data-slot="context-menu-trigger"]')!
                .dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, button: 2 })),
        );
        expect(document.querySelector('a[role="menuitem"][download]')?.getAttribute("href")).toBe(actions.downloadHref);
    } finally {
        await act(async () => root.unmount());
        host.remove();
    }
});
it.each([false, true])("切り取りはreadonlyで無効、コピーは選択があれば実行できる %s", async (selected) => {
    Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
    const host = document.createElement("div");
    document.body.append(host);
    const root = createRoot(host);
    const actions = { ...state(), libraryReadonly: true, cut: vi.fn(), copy: vi.fn() };
    if (selected)
        actions.selection.items = new Map([["/a", { size: 1, folder: false, readonly: true, entry: testEntry("/a") }]]);
    try {
        await act(async () =>
            root.render(
                <EntryActionContext.Provider value={actions}>
                    <EntryMenu>
                        <span>empty</span>
                    </EntryMenu>
                </EntryActionContext.Provider>,
            ),
        );
        for (const [label, callback] of [
            ["Cut", actions.cut],
            ["Copy", actions.copy],
        ] as const) {
            await act(async () =>
                host
                    .querySelector('[data-slot="context-menu-trigger"]')!
                    .dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, button: 2 })),
            );
            const item = [...document.querySelectorAll<HTMLElement>('[role="menuitem"]')].find(
                (item) => item.textContent === label,
            )!;
            const enabled = selected && label === "Copy";
            expect(item.getAttribute("aria-disabled")).toBe(enabled ? null : "true");
            await act(async () => item.click());
            expect(callback).toHaveBeenCalledTimes(enabled ? 1 : 0);
            await act(async () => item.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true })));
        }
    } finally {
        await act(async () => root.unmount());
        host.remove();
    }
});
it.each([false, true])(
    "貼り付けは readonly の宛先で無効、フォルダメニューはそのフォルダへ送る %s",
    async (readonly) => {
        const { TransferContext } = await import("../library/transfer");
        Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
        const host = document.createElement("div");
        document.body.append(host);
        const root = createRoot(host);
        const actions = { ...state(), folderPath: "/current", canCreate: !readonly, libraryReadonly: readonly };
        const transfer = {
            busy: false,
            canPaste: true,
            paste: vi.fn().mockResolvedValue(undefined),
            transfer: vi.fn().mockResolvedValue(undefined),
        };
        const entry = {
            path: "/target",
            name: "target",
            kind: "folder" as const,
            metadata: { size: 0, readonly: false },
        };
        try {
            await act(async () =>
                root.render(
                    <QueryClientProvider client={new QueryClient()}>
                        <TransferContext.Provider value={transfer}>
                            <EntryActionContext.Provider value={actions}>
                                <EntryMenu entry={entry}>
                                    <span>folder</span>
                                </EntryMenu>
                                <EntryToolbar />
                            </EntryActionContext.Provider>
                        </TransferContext.Provider>
                    </QueryClientProvider>,
                ),
            );
            const button = host.querySelector<HTMLButtonElement>('button[aria-label="Paste"]')!;
            expect(button.disabled).toBe(readonly);
            await act(async () => button.click());
            if (!readonly) expect(transfer.paste).toHaveBeenLastCalledWith({ libraryId: "ops", path: "/current" });
            await act(async () =>
                host
                    .querySelector('[data-slot="context-menu-trigger"]')!
                    .dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, button: 2 })),
            );
            const item = [...document.querySelectorAll<HTMLElement>('[role="menuitem"]')].find(
                (item) => item.textContent === "Paste",
            )!;
            expect(item.getAttribute("aria-disabled")).toBe(readonly ? "true" : null);
            await act(async () => item.click());
            if (readonly) expect(transfer.paste).not.toHaveBeenCalled();
            else
                await vi.waitFor(() =>
                    expect(transfer.paste).toHaveBeenLastCalledWith({ libraryId: "ops", path: "/target" }),
                );
        } finally {
            await act(async () => root.unmount());
            host.remove();
        }
    },
);

async function openMenu(actions: EntryActionState, entry?: Parameters<typeof EntryMenu>[0]["entry"]) {
    Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
    const host = document.createElement("div");
    document.body.append(host);
    const root = createRoot(host);
    await act(async () =>
        root.render(
            <EntryActionContext.Provider value={actions}>
                <EntryMenu entry={entry}>
                    <span>entry</span>
                </EntryMenu>
            </EntryActionContext.Provider>,
        ),
    );
    await act(async () =>
        host
            .querySelector('[data-slot="context-menu-trigger"]')!
            .dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, button: 2 })),
    );
    const items = () => [...document.querySelectorAll('[role="menuitem"]')].map((item) => item.textContent);
    return {
        items,
        select: (label: string) =>
            act(async () => {
                [...document.querySelectorAll<HTMLElement>('[role="menuitem"]')]
                    .find((item) => item.textContent === label)
                    ?.click();
            }),
        dispose: async () => {
            await act(async () => root.unmount());
            host.remove();
        },
    };
}
it("フォルダ表示の空き領域のメニューは、そのフォルダをフォルダ表示で開き、検索バーを開くよう求める", async () => {
    navigate.mockReset();
    requestSearchBar.mockReset();
    const menu = await openMenu({ ...state(), folderPath: "/a/b" });
    try {
        expect(menu.items()).toContain("Search in this folder");
        await menu.select("Search in this folder");
        expect(requestSearchBar).toHaveBeenCalledWith("folder:ops:/a/b");
        expect(navigate).toHaveBeenCalledWith({ href: "/browse/ops/a/b" });
    } finally {
        await menu.dispose();
    }
});
it("Entry のメニューと、Library を横断する画面のメニューには、フォルダ内の検索を出さない", async () => {
    const entry = { path: "/a", name: "a", kind: "file" as const, metadata: { size: 1, readonly: false } };
    const onEntry = await openMenu({ ...state(), folderPath: "/" }, entry);
    try {
        expect(onEntry.items()).not.toContain("Search in this folder");
    } finally {
        await onEntry.dispose();
    }
    const cross = await openMenu({ ...state(), libraryId: "*", crossLibrary: true });
    try {
        expect(cross.items()).not.toContain("Search in this folder");
        expect(cross.items()).toContain("Show in folder");
    } finally {
        await cross.dispose();
    }
});

it.each([
    ["a folder in folder view", false, { path: "/a", name: "a", kind: "folder" as const }, "ops:/a"],
    [
        "an archive in folder view",
        false,
        { path: "/b.zip", name: "b.zip", kind: "file" as const, file: { archive: true } },
        "ops:/b.zip",
    ],
    ["a folder in a Shelf", true, { path: "/photos/trips/a", name: "a", kind: "folder" as const }, "photos:/trips/a"],
    ["a file", false, { path: "/c.png", name: "c.png", kind: "file" as const, file: { archive: false } }, undefined],
])("offers Add to Shelf… on %s with its Library and path", async (_, crossLibrary, entry, start) => {
    Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
    const host = document.createElement("div");
    document.body.append(host);
    const root = createRoot(host);
    const actions = { ...state(), crossLibrary, libraryId: crossLibrary ? "*" : "ops" };
    try {
        await act(async () =>
            root.render(
                <QueryClientProvider client={new QueryClient()}>
                    <EntryActionContext.Provider value={actions}>
                        <EntryMenu entry={{ ...entry, metadata: { size: 0, readonly: false } }}>
                            <span>entry</span>
                        </EntryMenu>
                    </EntryActionContext.Provider>
                </QueryClientProvider>,
            ),
        );
        await act(async () =>
            host
                .querySelector('[data-slot="context-menu-trigger"]')!
                .dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, button: 2 })),
        );
        expect(document.querySelector("[data-start]")?.getAttribute("data-start")).toBe(start);
    } finally {
        await act(async () => root.unmount());
        host.remove();
    }
});

it.each([
    ["an archive in folder view that opens in the viewer", false, "/b.zip", true, "ops:/b.zip"],
    ["an archive in a Shelf that opens in the viewer", true, "/photos/b.zip", true, "photos:/b.zip"],
    ["an archive that opens as a folder", false, "/b.zip", false, undefined],
])("offers Open as folder on %s", async (_, crossLibrary, path, inViewer, opened) => {
    Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
    const host = document.createElement("div");
    document.body.append(host);
    const root = createRoot(host);
    const openAsFolder = vi.fn();
    const opensInViewer = vi.fn(() => inViewer);
    const actions = {
        ...state(),
        crossLibrary,
        libraryId: crossLibrary ? "*" : "ops",
        archives: { opensInViewer, openAsFolder },
    };
    const entry = {
        path,
        name: "b.zip",
        kind: "file" as const,
        file: { archive: true },
        metadata: { size: 0, readonly: false },
    };
    try {
        await act(async () =>
            root.render(
                <QueryClientProvider client={new QueryClient()}>
                    <EntryActionContext.Provider value={actions}>
                        <EntryMenu entry={entry}>
                            <span>entry</span>
                        </EntryMenu>
                    </EntryActionContext.Provider>
                </QueryClientProvider>,
            ),
        );
        await act(async () =>
            host
                .querySelector('[data-slot="context-menu-trigger"]')!
                .dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, button: 2 })),
        );
        const item = [...document.querySelectorAll<HTMLElement>('[role="menuitem"]')].find(
            (element) => element.textContent === "Open as folder",
        );
        if (opened === undefined) {
            expect(item).toBeUndefined();
            return;
        }
        await act(async () => item!.click());
        expect(openAsFolder).toHaveBeenCalledWith(...opened.split(":"));
    } finally {
        await act(async () => root.unmount());
        host.remove();
    }
});

it("offers no Open as folder on a folder", async () => {
    Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
    const host = document.createElement("div");
    document.body.append(host);
    const root = createRoot(host);
    const actions = { ...state(), archives: { opensInViewer: () => true, openAsFolder: vi.fn() } };
    try {
        await act(async () =>
            root.render(
                <QueryClientProvider client={new QueryClient()}>
                    <EntryActionContext.Provider value={actions}>
                        <EntryMenu
                            entry={{ path: "/a", name: "a", kind: "folder", metadata: { size: 0, readonly: false } }}
                        >
                            <span>entry</span>
                        </EntryMenu>
                    </EntryActionContext.Provider>
                </QueryClientProvider>,
            ),
        );
        await act(async () =>
            host
                .querySelector('[data-slot="context-menu-trigger"]')!
                .dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, button: 2 })),
        );
        expect([...document.querySelectorAll('[role="menuitem"]')].map((element) => element.textContent)).not.toContain(
            "Open as folder",
        );
    } finally {
        await act(async () => root.unmount());
        host.remove();
    }
});

/// A screen over several Libraries, as a normal Shelf's is: its Entries are keyed `/{libraryId}{path}`, and `videos` is read-only.
const shelfState = (): EntryActionState => ({
    ...state(),
    libraryId: "*",
    crossLibrary: true,
    drag: true,
    readonlyLibrary: (libraryId) => libraryId === "videos",
});
const transferState = () => ({
    busy: false,
    canPaste: true,
    paste: vi.fn().mockResolvedValue(undefined),
    upload: vi.fn().mockResolvedValue(undefined),
    transfer: vi.fn().mockResolvedValue(undefined),
});
const tile = (path: string, folder = true) => ({
    path,
    name: path.split("/").at(-1) ?? path,
    kind: folder ? ("folder" as const) : ("file" as const),
    metadata: { size: 0, readonly: false },
});
async function renderShelf(actions: EntryActionState, transfer: ReturnType<typeof transferState>, entries: string[]) {
    Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
    const host = document.createElement("div");
    document.body.append(host);
    const root = createRoot(host);
    await act(async () =>
        root.render(
            <QueryClientProvider client={new QueryClient()}>
                <TransferContext.Provider value={transfer}>
                    <EntryActionContext.Provider value={actions}>
                        {entries.map((path) => (
                            <EntryMenu key={path} entry={tile(path, !path.endsWith(".png"))}>
                                <span>{path}</span>
                            </EntryMenu>
                        ))}
                        <EntryMenu>
                            <span data-space>space</span>
                        </EntryMenu>
                        <EntryToolbar />
                    </EntryActionContext.Provider>
                </TransferContext.Provider>
            </QueryClientProvider>,
        ),
    );
    const triggers = () => [...host.querySelectorAll<HTMLElement>('[data-slot="context-menu-trigger"]')];
    return {
        host,
        triggers,
        space: () => need(triggers().at(-1)),
        dispose: async () => {
            await act(async () => root.unmount());
            host.remove();
        },
    };
}
const menuItems = () => [...document.querySelectorAll<HTMLElement>('[role="menuitem"]')];
const toolbarButtons = (host: HTMLElement) =>
    [...host.querySelectorAll("button")].map((button) => button.getAttribute("aria-label"));
const openContextMenu = (element: Element) =>
    act(async () => element.dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, button: 2 })));
/// The drag a browser makes: one `DataTransfer` shared by the events of a drag.
function dragData() {
    const values = new Map<string, string>();
    return {
        types: [ENTRY_MIME],
        effectAllowed: "none",
        dropEffect: "none",
        setData: (key: string, value: string) => values.set(key, value),
        getData: (key: string) => values.get(key) ?? "",
    };
}
const fire = (element: Element, type: string, dataTransfer: unknown, altKey = false) =>
    act(async () => {
        const event = new Event(type, { bubbles: true, cancelable: true });
        Object.assign(event, { dataTransfer, altKey, relatedTarget: null });
        element.dispatchEvent(event);
    });

it("offers new folder and paste in a Shelf only where the open node is its current folder, and sends them there", async () => {
    const transfer = transferState();
    const actions = { ...shelfState(), canCreate: true, destination: { libraryId: "photos", path: "/trips/a" } };
    const view = await renderShelf(actions, transfer, []);
    try {
        expect(toolbarButtons(view.host)).toEqual(expect.arrayContaining(["New folder", "Paste"]));
        await act(async () => need(view.host.querySelector<HTMLButtonElement>('button[aria-label="Paste"]')).click());
        expect(transfer.paste).toHaveBeenLastCalledWith({ libraryId: "photos", path: "/trips/a" });
        await openContextMenu(view.space());
        expect(menuItems().map((item) => item.textContent)).toEqual(expect.arrayContaining(["New folder", "Paste"]));
        await act(async () => need(menuItems().find((item) => item.textContent === "Paste")).click());
        await vi.waitFor(() =>
            expect(transfer.paste).toHaveBeenLastCalledWith({ libraryId: "photos", path: "/trips/a" }),
        );
    } finally {
        await view.dispose();
    }
    const row = await renderShelf({ ...shelfState(), canCreate: false }, transfer, []);
    try {
        expect(toolbarButtons(row.host)).not.toContain("New folder");
        expect(toolbarButtons(row.host)).not.toContain("Paste");
        expect(toolbarButtons(row.host)).toContain("Show in folder");
        await openContextMenu(row.space());
        const labels = menuItems().map((item) => item.textContent);
        expect(labels).not.toContain("New folder");
        expect(labels).not.toContain("Paste");
    } finally {
        await row.dispose();
    }
});

it("pastes into a folder tile of a Shelf in the Library the tile is in, and refuses a tile of a read-only Library", async () => {
    const transfer = transferState();
    const actions = { ...shelfState(), canCreate: true, destination: { libraryId: "photos", path: "/trips/a" } };
    const view = await renderShelf(actions, transfer, ["/videos/book", "/photos/trips/b"]);
    try {
        await openContextMenu(need(view.triggers()[0]));
        const readonly = need(menuItems().find((item) => item.textContent === "Paste"));
        expect(readonly.getAttribute("aria-disabled")).toBe("true");
        await act(async () => document.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true })));
        await openContextMenu(need(view.triggers()[1]));
        const writable = need(
            menuItems().find((item) => item.textContent === "Paste" && item.getAttribute("aria-disabled") !== "true"),
        );
        await act(async () => writable.click());
        await vi.waitFor(() =>
            expect(transfer.paste).toHaveBeenLastCalledWith({ libraryId: "photos", path: "/trips/b" }),
        );
    } finally {
        await view.dispose();
    }
});

it("moves Entries dragged in a Shelf into a folder tile, copies with Alt, and refuses read-only places and a selection across Libraries", async () => {
    const transfer = transferState();
    const actions = { ...shelfState(), canCreate: false };
    const view = await renderShelf(actions, transfer, [
        "/photos/trips/b",
        "/videos/book",
        "/photos/x.png",
        "/videos/y.png",
    ]);
    const [target, readonlyTarget, dragged, readonlyDragged] = view.triggers();
    try {
        const data = dragData();
        await fire(need(dragged), "dragstart", data);
        expect(actions.setSelection).toHaveBeenCalledTimes(1);
        await fire(need(target), "drop", data);
        expect(transfer.transfer).toHaveBeenLastCalledWith(
            { mode: "cut", libraryId: "photos", entries: [{ path: "/x.png", folder: false }] },
            { libraryId: "photos", path: "/trips/b" },
        );
        const copy = dragData();
        await fire(need(dragged), "dragstart", copy);
        await fire(need(target), "drop", copy, true);
        expect(transfer.transfer).toHaveBeenLastCalledWith(
            expect.objectContaining({ mode: "copy", libraryId: "photos" }),
            { libraryId: "photos", path: "/trips/b" },
        );
        // A folder of a read-only Library, and another Library than the dragged Entry's, are refused.
        transfer.transfer.mockClear();
        const refused = dragData();
        await fire(need(dragged), "dragstart", refused);
        await fire(need(readonlyTarget), "drop", refused);
        expect(transfer.transfer).not.toHaveBeenCalled();
        endEntryDrag();
        // A folder of a read-only Library takes no drop, also from its own Library with Alt not pressed.
        const fromReadonly = dragData();
        await fire(need(readonlyDragged), "dragstart", fromReadonly);
        await fire(need(readonlyTarget), "drop", fromReadonly);
        expect(transfer.transfer).not.toHaveBeenCalled();
        endEntryDrag();
        // A drag of a selection that spans Libraries does not start.
        const spanning = {
            ...actions,
            selection: {
                items: new Map([
                    ["/photos/x.png", { size: 1, folder: false, readonly: false, entry: testEntry("/photos/x.png") }],
                    ["/videos/y.png", { size: 1, folder: false, readonly: true, entry: testEntry("/videos/y.png") }],
                ]),
                anchor: undefined,
            },
        };
        await view.dispose();
        const again = await renderShelf(spanning, transfer, ["/photos/x.png"]);
        const start = new Event("dragstart", { bubbles: true, cancelable: true });
        Object.defineProperty(start, "dataTransfer", { value: dragData() });
        await act(async () => need(again.triggers()[0]).dispatchEvent(start));
        expect(start.defaultPrevented).toBe(true);
        await again.dispose();
    } finally {
        endEntryDrag();
    }
});

it("does not drag the Entries of a Shelf that has no tree to drop them on", async () => {
    const transfer = transferState();
    const view = await renderShelf({ ...shelfState(), drag: false }, transfer, ["/photos/trips/b"]);
    try {
        expect(need(view.triggers()[0]).getAttribute("draggable")).toBe("false");
        const data = dragData();
        await fire(need(view.triggers()[0]), "drop", data);
        expect(transfer.transfer).not.toHaveBeenCalled();
    } finally {
        await view.dispose();
    }
});

it("uploads files dropped from the OS into the open node, and into a folder tile of a Shelf, and nowhere on its row", async () => {
    const files = { types: ["Files"], dropEffect: "none", files: [new File(["x"], "x.png")], items: [] };
    const nodeTransfer = transferState();
    const node = await renderShelf(
        { ...shelfState(), canCreate: true, destination: { libraryId: "photos", path: "/trips/a" } },
        nodeTransfer,
        ["/photos/trips/b"],
    );
    try {
        await fire(node.space(), "drop", files);
        await vi.waitFor(() =>
            expect(nodeTransfer.upload).toHaveBeenLastCalledWith([expect.objectContaining({ path: "x.png" })], {
                libraryId: "photos",
                path: "/trips/a",
            }),
        );
        await fire(need(node.triggers()[0]), "drop", files);
        await vi.waitFor(() =>
            expect(nodeTransfer.upload).toHaveBeenLastCalledWith([expect.objectContaining({ path: "x.png" })], {
                libraryId: "photos",
                path: "/trips/b",
            }),
        );
    } finally {
        await node.dispose();
    }
    const rowTransfer = transferState();
    const row = await renderShelf(shelfState(), rowTransfer, ["/photos/trips/b"]);
    try {
        await fire(row.space(), "drop", files);
        await fire(need(row.triggers()[0]), "drop", files);
        expect(rowTransfer.upload).not.toHaveBeenCalled();
    } finally {
        await row.dispose();
    }
});

it("judges an Entry that is not selected by its own Library when it is dragged or its menu is opened, not by the selection's", async () => {
    const transfer = transferState();
    const readonlySelected = {
        ...shelfState(),
        selection: {
            items: new Map([
                ["/videos/y.png", { size: 1, folder: false, readonly: true, entry: testEntry("/videos/y.png") }],
            ]),
            anchor: undefined,
        },
        // What the Shelf says about a selection that includes a read-only Library's Entry.
        libraryReadonly: true,
    };
    const view = await renderShelf(readonlySelected, transfer, ["/photos/x.png"]);
    try {
        const tileTrigger = need(view.triggers()[0]);
        const start = new Event("dragstart", { bubbles: true, cancelable: true });
        Object.defineProperty(start, "dataTransfer", { value: dragData() });
        await act(async () => tileTrigger.dispatchEvent(start));
        const dragged = vi.mocked(readonlySelected.setSelection).mock.calls.at(-1)?.[0].items.get("/photos/x.png");
        expect(dragged?.readonly).toBe(false);
        vi.mocked(readonlySelected.setSelection).mockClear();
        await openContextMenu(tileTrigger);
        const selected = vi.mocked(readonlySelected.setSelection).mock.calls.at(-1)?.[0].items.get("/photos/x.png");
        expect(selected?.readonly).toBe(false);
    } finally {
        endEntryDrag();
        await view.dispose();
    }
});

it("uploads nothing from the OS into a current folder that cannot be changed", async () => {
    const files = { types: ["Files"], dropEffect: "none", files: [new File(["x"], "x.png")], items: [] };
    const transfer = transferState();
    const view = await renderShelf(
        { ...shelfState(), canCreate: false, destination: { libraryId: "photos", path: "/trips/locked" } },
        transfer,
        ["/photos/trips/b"],
    );
    try {
        await fire(view.space(), "drop", files);
        expect(transfer.upload).not.toHaveBeenCalled();
    } finally {
        await view.dispose();
    }
});
