// @vitest-environment jsdom
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { act } from "react";
import { createRoot } from "react-dom/client";
import { expect, it, vi } from "vitest";
import { ENTRY_MIME, endEntryDrag } from "../library/dnd";
import type { Entry } from "../library/entries";
import { folderListingStore, refreshLibrary } from "../library/listing";
import { TransferContext, type TransferState } from "../library/transfer";
import { entryPage } from "../testing/entryPages";
import { seedFolderSettings, stubChangingMatchMedia, stubResizeObserver } from "../testing/preferences";
import { Tree, type TreeChecks } from "./Tree";

// `list` answers `POST /entries`, `post` the commands, and `get` the other reads.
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
/// The listings asked for: the folder and the offset of each page.
const listed = () =>
    list.mock.calls.map(([options]) => ({
        path: options.body.scope.locations[0].path,
        offset: options.body.page.offset,
    }));
vi.mock("@tanstack/react-router", () => ({ useNavigate: () => navigate }));
// jsdom は layout を計算しないので、viewport と scroll だけを固定する。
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
            const [first, setFirst] = useState(0);
            return {
                scrollOffset: first * 32,
                scrollRect: { height: 600, width: 224 },
                measure: () => {},
                scrollToIndex: (index: number) => setFirst(Math.max(0, index - 10)),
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

async function wait(assertion: () => void) {
    await vi.waitFor(async () => {
        await act(async () => {
            await Promise.resolve();
        });
        assertion();
    });
}
async function harness(
    narrow = false,
    folderCount = 0,
    blockLaterPages = false,
    probes: boolean | "ready" = false,
    checks?: TreeChecks,
    shelf?: { onSelect: (location: { libraryId: string; path: string }) => void },
    transfer?: TransferState,
) {
    Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
    const folder = (path: string): Entry => ({
        path,
        name: path.split("/").at(-1)!,
        kind: "folder",
        metadata: { size: 0, readonly: false },
    });
    const archive: Entry = {
        path: "/pack.zip",
        name: "pack.zip",
        kind: "file",
        file: { archive: true },
        metadata: { size: 0, readonly: false },
    };
    const children = new Map<string, Entry[]>([
        [
            "/",
            folderCount
                ? Array.from({ length: folderCount }, (_, i) => folder(`/folder-${String(i).padStart(5, "0")}`))
                : [folder("/tree"), archive],
        ],
        ["/tree", []],
    ]);
    let snapshot = 0;
    const response = (data: unknown, status = 200) => ({ data, response: new Response(null, { status }) });
    get.mockImplementation(async (route, options) => {
        if (route === "/libraries")
            return response({
                libraries: [
                    { id: "ops", name: "Ops", readonly: false },
                    ...(folderCount ? [] : [{ id: "ro", name: "Ro", readonly: true }]),
                ],
            });
        const path = options.params.query.path;
        if (route.endsWith("/child-probe"))
            return probes === "ready"
                ? response({ hasChildren: false, sourceVersion: "v1", maxAgeMs: 30000 })
                : new Promise(() => {});
        if (route.endsWith("/metadata"))
            return response({ entry: { ...folder(path), metadata: { size: 0, readonly: path.endsWith(".zip") } } });
        throw new Error(route);
    });
    list.mockImplementation(async (options) => {
        const [{ libraryId, path }] = options.body.scope.locations;
        const entries = libraryId === "ro" ? [] : (children.get(path) ?? []);
        const offset = options.body.page.offset ?? 0;
        if (blockLaterPages && offset > 0) return new Promise(() => {});
        return entryPage(libraryId, entries.slice(offset, offset + 200), {
            offset,
            totalCount: entries.length,
            snapshot: String(snapshot),
        });
    });
    post.mockImplementation(async (route, options) => {
        snapshot++;
        if (route.endsWith("/move")) {
            const src = options.body.sources[0].path;
            const parent = src.slice(0, src.lastIndexOf("/")) || "/";
            const items = children.get(parent)!;
            const index = items.findIndex((entry) => entry.path === src);
            const changed = {
                ...items[index]!,
                path: options.body.destination.path,
                name: options.body.destination.path.split("/").at(-1)!,
            };
            items[index] = changed;
            return response({ operation: { status: "succeeded", failedEntries: [], resultEntries: [changed] } }, 202);
        }
        if (route.endsWith("/delete")) {
            for (const [path, entries] of children)
                children.set(
                    path,
                    entries.filter(
                        (entry) => !options.body.targets.some((target: { path: string }) => target.path === entry.path),
                    ),
                );
            return response({ operation: { status: "succeeded", failedEntries: [] } }, 202);
        }
        const path = options.body.path;
        const parent = path.slice(0, path.lastIndexOf("/")) || "/";
        const entry = folder(path);
        children.set(parent, [...(children.get(parent) ?? []), entry]);
        return response({ entry }, 201);
    });
    const media = stubChangingMatchMedia(narrow);
    const restoreResize = stubResizeObserver();
    const client = new QueryClient();
    if (probes)
        client.setQueryData(["capabilities"], { summaryListing: false, entryDetails: false, childProbes: true });
    const host = document.createElement("div");
    document.body.append(host);
    const root = createRoot(host);
    await act(async () =>
        root.render(
            <QueryClientProvider client={client}>
                <TransferContext.Provider value={transfer}>
                    <Tree location={{ libraryId: "ops", path: "/" }} checks={checks} {...shelf} />
                </TransferContext.Provider>
            </QueryClientProvider>,
        ),
    );
    await wait(() => expect(host.textContent).toContain(folderCount ? "folder-00000" : "tree"));
    const item = (name: string) =>
        [...host.querySelectorAll<HTMLElement>('[role="treeitem"]')].find((item) => item.textContent === name)!;
    const menu = async (name: string) => {
        await act(async () => item(name).dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, button: 2 })));
    };
    const select = async (label: string) => {
        const target = [...document.querySelectorAll<HTMLElement>('[role="menuitem"]')].find(
            (item) => item.textContent === label,
        )!;
        await wait(() => expect(target.getAttribute("aria-disabled")).not.toBe("true"));
        await act(async () => target.click());
    };
    const type = async (value: string) => {
        await wait(() => expect(document.querySelector('input[aria-label="Name"]')).not.toBeNull());
        const input = document.querySelector<HTMLInputElement>('input[aria-label="Name"]')!;
        expect(document.activeElement).toBe(input);
        await act(async () => {
            Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(input, value);
            input.dispatchEvent(new Event("input", { bubbles: true }));
        });
        await act(async () =>
            document.querySelector<HTMLButtonElement>('[role="dialog"] button[type="submit"]')!.click(),
        );
    };
    return {
        client,
        host,
        item,
        menu,
        select,
        type,
        resize: async (value: boolean) => {
            await act(async () => media.setNarrow(value));
        },
        dispose: async () => {
            await act(async () => root.unmount());
            host.remove();
            client.clear();
            media.restore();
            restoreResize();
            get.mockReset();
            list.mockReset();
            post.mockReset();
            navigate.mockReset();
        },
    };
}
it("閉じたフォルダを展開し、その直下で作成・名前の変更・削除", async () => {
    const h = await harness();
    try {
        await h.menu("tree");
        await h.select("New folder");
        await wait(() => expect(document.querySelector('[role="dialog"]')?.textContent).toContain("Create in: /tree"));
        await h.type("made");
        await wait(() => expect(h.item("made")).toBeDefined());
        expect(h.item("tree").getAttribute("aria-expanded")).toBe("true");
        expect(post.mock.calls[0]![1].body).toEqual({ path: "/tree/made", createParents: false });
        await h.menu("made");
        await h.select("Rename");
        await wait(() =>
            expect(document.querySelector('[role="dialog"]')?.textContent).toContain("Target: /tree/made"),
        );
        expect(document.querySelector<HTMLInputElement>('input[aria-label="Name"]')!.value).toBe("made");
        await h.type("made2");
        await wait(() => expect(h.item("made2")).toBeDefined());
        await h.menu("made2");
        await h.select("Delete");
        await act(async () =>
            [...document.querySelectorAll<HTMLButtonElement>('[role="alertdialog"] button')]
                .find((b) => b.textContent === "Delete")!
                .click(),
        );
        await wait(() => expect(h.item("made2")).toBeUndefined());
        expect(navigate).not.toHaveBeenCalled();
    } finally {
        await h.dispose();
    }
});
it("archive はファイルとして移し、ルートは rename/delete 非表示、readonly は無効", async () => {
    const h = await harness();
    try {
        await h.menu("pack.zip");
        await h.select("Rename");
        await h.type("renamed.zip");
        await wait(() => expect(h.item("renamed.zip")).toBeDefined());
        expect(post.mock.calls[0]![0]).toBe("/entries/move");
        expect(post.mock.calls[0]![1].body.sources[0].view).toBe("file");
        await h.menu("Ops");
        expect([...document.querySelectorAll('[role="menuitem"]')].map((item) => item.textContent)).toEqual([
            "New folder",
            "Paste",
            "Search in this folder",
            "Add to Shelf…",
        ]);
        await act(async () =>
            document.activeElement!.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true })),
        );
        await h.menu("Ro");
        expect(document.querySelector('[role="menuitem"]')?.getAttribute("aria-disabled")).toBe("true");
    } finally {
        await h.dispose();
    }
});
it("「このフォルダ内を検索」は、そのフォルダをフォルダ表示で開き、検索バーを開くよう求める", async () => {
    const h = await harness();
    try {
        await h.menu("tree");
        await h.select("Search in this folder");
        expect(navigate).toHaveBeenLastCalledWith({
            href: "/browse/ops/tree",
            state: { searchBar: expect.any(String) },
        });
    } finally {
        await h.dispose();
    }
});
it("狭いツリーにはメニューを出さない", async () => {
    const h = await harness(true);
    try {
        await h.menu("tree");
        expect(document.querySelector('[role="menu"]')).toBeNull();
    } finally {
        await h.dispose();
    }
});

it("狭い画面では行の高さを 44 CSS px にし、名前の全文を title に持たせ、展開の操作は 24 CSS px 以上にする", async () => {
    for (const [narrow, height] of [
        [false, "32px"],
        [true, "44px"],
    ] as const) {
        const h = await harness(narrow);
        try {
            const row = await vi.waitFor(() => {
                const found = [...h.host.querySelectorAll<HTMLElement>('[role="treeitem"]')].find(
                    (item) => item.textContent === "tree",
                );
                if (found === undefined) throw new Error("no row");
                return found;
            });
            expect(row.closest<HTMLElement>("[style*=translateY]")?.style.height).toBe(height);
            expect(row.querySelector("[title]")?.getAttribute("title")).toBe("tree");
            // jsdom does not lay out: the unfold toggle is 24 CSS px wide and fills the height inside the row, at least 24 by 24 (§6.1).
            expect(row.querySelector('span[aria-hidden="true"]')?.classList).toContain("w-6");
            expect(row.querySelector('span[aria-hidden="true"]')?.classList).toContain("self-stretch");
        } finally {
            await h.dispose();
        }
    }
});
it("ツリーの入力と削除確認も狭い画面への切り替えで取り消す", async () => {
    const h = await harness();
    try {
        await h.menu("tree");
        await h.select("New folder");
        await wait(() => expect(document.querySelector('input[aria-label="Name"]')).not.toBeNull());
        await h.resize(true);
        expect(document.querySelector('input[aria-label="Name"]')).toBeNull();
        expect(post).not.toHaveBeenCalled();
        await h.resize(false);
        await h.menu("tree");
        await h.select("Rename");
        await wait(() => expect(document.querySelector('input[aria-label="Name"]')).not.toBeNull());
        await h.resize(true);
        expect(document.querySelector('input[aria-label="Name"]')).toBeNull();
        expect(post).not.toHaveBeenCalled();
        await h.resize(false);
        await h.menu("tree");
        await h.select("Delete");
        expect(document.querySelector("[role=alertdialog]")).not.toBeNull();
        await h.resize(true);
        expect(document.querySelector("[role=alertdialog]")).toBeNull();
        expect(post).not.toHaveBeenCalled();
        await h.resize(false);
        expect(document.querySelector("[role=alertdialog]")).toBeNull();
    } finally {
        await h.dispose();
    }
});

it("22432 件でも最初のページだけで可視行を描画し、遅い続きに待たされない", async () => {
    const h = await harness(false, 22432, true);
    try {
        expect(h.item("folder-00000")).toBeDefined();
        expect(h.host.querySelectorAll('[role="treeitem"]').length).toBeLessThan(200);
        expect(listed().map((page) => page.offset)).toEqual([0]);
        await act(async () => h.item("folder-00000").click());
        expect(navigate).toHaveBeenCalled();
    } finally {
        await h.dispose();
    }
});

it("End は末尾のページだけを取得して画面外の行へフォーカスする", async () => {
    const h = await harness(false, 22432);
    try {
        const tree = h.host.querySelector('[role="tree"]')!;
        await act(async () => tree.dispatchEvent(new KeyboardEvent("keydown", { key: "End", bubbles: true })));
        await wait(() => expect(document.activeElement?.textContent).toContain("folder-22431"));
        expect(new Set(listed().map((page) => page.offset))).toEqual(new Set([0, 22400]));
        expect(h.host.querySelectorAll('[role="treeitem"]').length).toBeLessThan(200);
    } finally {
        await h.dispose();
    }
});

it("親を閉じると展開状態を保った子の購読も止め、変更通知で非表示の子を再取得しない", async () => {
    const h = await harness();
    try {
        const tree = h.host.querySelector('[role="tree"]')!;
        await act(async () => tree.dispatchEvent(new KeyboardEvent("keydown", { key: "ArrowDown", bubbles: true })));
        await wait(() => expect(document.activeElement?.textContent).toContain("tree"));
        await act(async () => tree.dispatchEvent(new KeyboardEvent("keydown", { key: "ArrowRight", bubbles: true })));
        await wait(() => expect(listed().some((page) => page.path === "/tree")).toBe(true));
        await act(async () => h.item("Ops").querySelector<HTMLElement>("span[aria-hidden]")!.click());
        await wait(() => expect(h.item("tree")).toBeUndefined());
        list.mockClear();
        await act(async () => refreshLibrary(h.client, "ops"));
        expect(listed().filter((page) => page.path === "/tree")).toHaveLength(0);
    } finally {
        await h.dispose();
    }
});

it("可視行の探査だけを送り、探査と後続ページが止まっても子一覧を開始する", async () => {
    const h = await harness(false, 22432, true, true);
    try {
        await wait(() => expect(get.mock.calls.filter(([route]) => route.endsWith("/child-probe"))).toHaveLength(1));
        const probe = get.mock.calls.find(([route]) => route.endsWith("/child-probe"))!;
        expect(probe[1].params.query.path).toBe("/folder-00000");
        const tree = h.host.querySelector('[role="tree"]')!;
        await act(async () => tree.dispatchEvent(new KeyboardEvent("keydown", { key: "ArrowDown", bubbles: true })));
        await act(async () => tree.dispatchEvent(new KeyboardEvent("keydown", { key: "ArrowRight", bubbles: true })));
        await wait(() => expect(listed().some((page) => page.path === "/folder-00000")).toBe(true));
        expect(get.mock.calls.filter(([route]) => route.endsWith("/child-probe"))).toHaveLength(1);
    } finally {
        await h.dispose();
    }
});

it("22k件のうち実際に見える行だけを探査し、End後に画面外の行を探査し続けない", async () => {
    const h = await harness(false, 22432, false, "ready");
    try {
        await wait(() =>
            expect(get.mock.calls.filter(([route]) => route.endsWith("/child-probe")).length).toBeGreaterThan(1),
        );
        const initial = get.mock.calls.filter(([route]) => route.endsWith("/child-probe"));
        expect(initial.length).toBeLessThanOrEqual(19);
        expect(initial.every(([, options]) => Number(options.params.query.path.split("-").at(-1)) < 19)).toBe(true);
        const tree = h.host.querySelector('[role="tree"]')!;
        await act(async () => tree.dispatchEvent(new KeyboardEvent("keydown", { key: "End", bubbles: true })));
        await wait(() => expect(document.activeElement?.textContent).toContain("folder-22431"));
        const requests = get.mock.calls.filter(([route]) => route.endsWith("/child-probe"));
        expect(requests.length).toBeLessThan(40);
        await act(async () => h.item("folder-22431").click());
        expect(navigate).toHaveBeenCalled();
    } finally {
        await h.dispose();
    }
});

it("起点を選ぶツリーは、フォルダと archive にチェックを持ち、押すと開かずにチェックを切り替える", async () => {
    const checked = new Set(["ops:/pack.zip"]);
    const onToggle = vi.fn();
    const h = await harness(false, 0, false, false, {
        isChecked: (libraryId, path) => checked.has(`${libraryId}:${path}`),
        onToggle,
    });
    try {
        expect(h.host.querySelector('[role="tree"]')?.getAttribute("aria-multiselectable")).toBe("true");
        expect(h.item("tree").getAttribute("aria-checked")).toBe("false");
        expect(h.item("pack.zip").getAttribute("aria-checked")).toBe("true");
        expect(h.item("Ro").getAttribute("aria-checked")).toBe("false");
        await act(async () => h.item("tree").click());
        expect(onToggle).toHaveBeenLastCalledWith("ops", "/tree", true);
        await act(async () => h.item("pack.zip").click());
        expect(onToggle).toHaveBeenLastCalledWith("ops", "/pack.zip", false);
        expect(navigate).not.toHaveBeenCalled();
        await h.menu("tree");
        expect(document.querySelector('[role="menu"]')).toBeNull();
    } finally {
        await h.dispose();
    }
});

it("opens an archive as a folder even where archives open in the viewer", async () => {
    const h = await harness();
    try {
        seedFolderSettings(h.client, [{ libraryId: "ops", path: "/", display: { archiveOpen: "viewer" } }]);
        await act(async () => h.item("pack.zip").click());
        expect(navigate).toHaveBeenLastCalledWith({ href: "/browse/ops/pack.zip" });
    } finally {
        await h.dispose();
    }
});

const menuLabels = () => [...document.querySelectorAll('[role="menuitem"]')].map((item) => item.textContent);

it("gives a node of the tree under a Shelf the folder menu with Show in folder, and it works", async () => {
    const onSelect = vi.fn();
    const h = await harness(false, 0, false, false, undefined, { onSelect });
    try {
        await h.menu("tree");
        expect(menuLabels()).toEqual([
            "New folder",
            "Paste",
            "Search in this folder",
            "Show in folder",
            "Add to Shelf…",
            "Rename",
            "Delete",
        ]);
        await h.select("Show in folder");
        expect(navigate).toHaveBeenLastCalledWith({ href: "/browse/ops?reveal=tree" });
        await h.menu("tree");
        await h.select("Search in this folder");
        expect(navigate).toHaveBeenLastCalledWith({
            href: "/browse/ops/tree",
            state: { searchBar: expect.any(String) },
        });
        await h.menu("tree");
        await h.select("New folder");
        await wait(() => expect(document.querySelector('[role="dialog"]')?.textContent).toContain("Create in: /tree"));
        await h.type("made");
        await wait(() => expect(h.item("made")).toBeDefined());
        expect(post.mock.calls[0]?.[1].body).toEqual({ path: "/tree/made", createParents: false });
        expect(onSelect).not.toHaveBeenCalled();
    } finally {
        await h.dispose();
    }
});

it("renames and deletes a node of the tree under a Shelf as the Library tree does", async () => {
    const h = await harness(false, 0, false, false, undefined, { onSelect: vi.fn() });
    try {
        await h.menu("tree");
        await h.select("Rename");
        await h.type("tree2");
        await wait(() => expect(h.item("tree2")).toBeDefined());
        expect(post.mock.calls[0]?.[0]).toMatch(/move$/);
        await h.menu("tree2");
        await h.select("Delete");
        await act(async () =>
            [...document.querySelectorAll<HTMLButtonElement>('[role="alertdialog"] button')]
                .find((b) => b.textContent === "Delete")
                ?.click(),
        );
        await wait(() => expect(h.item("tree2")).toBeUndefined());
    } finally {
        await h.dispose();
    }
});

it("takes drops on the nodes of the tree under a Shelf: a move, and a copy with Alt, and none into a read-only folder or an archive", async () => {
    const transfer = {
        busy: false,
        canPaste: true,
        paste: vi.fn().mockResolvedValue(undefined),
        transfer: vi.fn().mockResolvedValue(undefined),
    };
    const h = await harness(false, 0, false, false, undefined, { onSelect: vi.fn() }, transfer);
    const values = new Map<string, string>([
        [ENTRY_MIME, JSON.stringify({ libraryId: "ops", entries: [{ path: "/photo.png", folder: false }] })],
    ]);
    const data = { types: [ENTRY_MIME], dropEffect: "none", getData: (key: string) => values.get(key) ?? "" };
    const drop = async (name: string, altKey: boolean) =>
        act(async () => {
            const event = new Event("drop", { bubbles: true, cancelable: true });
            Object.assign(event, { dataTransfer: data, altKey, relatedTarget: null });
            h.item(name).dispatchEvent(event);
        });
    try {
        await drop("tree", false);
        expect(transfer.transfer).toHaveBeenLastCalledWith(
            { mode: "cut", libraryId: "ops", entries: [{ path: "/photo.png", folder: false }] },
            { libraryId: "ops", path: "/tree" },
        );
        await drop("tree", true);
        expect(transfer.transfer).toHaveBeenLastCalledWith(expect.objectContaining({ mode: "copy" }), {
            libraryId: "ops",
            path: "/tree",
        });
        transfer.transfer.mockClear();
        await drop("pack.zip", false);
        await drop("Ro", false);
        expect(transfer.transfer).not.toHaveBeenCalled();
    } finally {
        endEntryDrag();
        await h.dispose();
    }
});

it("takes no drops and has no menu on the tree that chooses locations", async () => {
    const transfer = { busy: false, canPaste: true, paste: vi.fn(), transfer: vi.fn() };
    const h = await harness(false, 0, false, false, { isChecked: () => false, onToggle: vi.fn() }, undefined, transfer);
    try {
        await h.menu("tree");
        expect(document.querySelector('[role="menu"]')).toBeNull();
        const event = new Event("drop", { bubbles: true, cancelable: true });
        Object.assign(event, {
            dataTransfer: {
                types: [ENTRY_MIME],
                getData: () => JSON.stringify({ libraryId: "ops", entries: [{ path: "/a", folder: false }] }),
            },
        });
        await act(async () => h.item("tree").dispatchEvent(event));
        expect(transfer.transfer).not.toHaveBeenCalled();
    } finally {
        endEntryDrag();
        await h.dispose();
    }
});

it("gives the tree under a Shelf no menu and no drop on a narrow screen", async () => {
    const transfer = { busy: false, canPaste: true, paste: vi.fn(), transfer: vi.fn() };
    const h = await harness(true, 0, false, false, undefined, { onSelect: vi.fn() }, transfer);
    try {
        await h.menu("tree");
        expect(document.querySelector('[role="menu"]')).toBeNull();
        const event = new Event("drop", { bubbles: true, cancelable: true });
        Object.assign(event, {
            dataTransfer: {
                types: [ENTRY_MIME],
                getData: () => JSON.stringify({ libraryId: "ops", entries: [{ path: "/a", folder: false }] }),
            },
        });
        await act(async () => h.item("tree").dispatchEvent(event));
        expect(transfer.transfer).not.toHaveBeenCalled();
    } finally {
        endEntryDrag();
        await h.dispose();
    }
});

it("asks for the details of a node while an Entry is dragged over it, since a drop needs to know whether it is read-only", async () => {
    const h = await harness(false, 0, false, false, undefined, { onSelect: vi.fn() });
    const store = folderListingStore(h.client, "ops", "/", { key: "name", order: "asc" }, true);
    const ask = vi.spyOn(store, "setDetailPriority");
    const release = vi.spyOn(store, "releaseDetailPriority");
    const fire = (type: string, data: object) =>
        act(async () => {
            const event = new Event(type, { bubbles: true, cancelable: true });
            Object.assign(event, { dataTransfer: data, relatedTarget: null });
            h.item("tree").dispatchEvent(event);
        });
    try {
        // Files from the OS and a drag that is not of Entries do not ask.
        await fire("dragenter", { types: ["Files"] });
        expect(ask).not.toHaveBeenCalled();
        await fire("dragenter", { types: [ENTRY_MIME] });
        expect(ask).toHaveBeenLastCalledWith(expect.anything(), ["/tree"]);
        await fire("dragleave", { types: [ENTRY_MIME] });
        expect(release).toHaveBeenCalled();
    } finally {
        await h.dispose();
    }
});
