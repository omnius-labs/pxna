// @vitest-environment jsdom
import { QueryClientProvider } from "@tanstack/react-query";
import { RouterProvider } from "@tanstack/react-router";
import { act } from "react";
import { createRoot } from "react-dom/client";
import { expect, it, vi } from "vitest";
import type { Entry } from "../library/entries";
import { DEFAULT_PREFERENCES } from "../library/preferences";
import { entryPage, FULL_LISTING_CAPABILITIES } from "../testing/entryPages";
import { seedPreferences, stubChangingMatchMedia, stubResizeObserver } from "../testing/preferences";
import { loadRouterAt } from "../testing/router";

// `list` answers `POST /entries`, `post` the commands, and `get` the other reads.
const { get, list, post } = vi.hoisted(() => ({ get: vi.fn(), list: vi.fn(), post: vi.fn() }));
vi.mock("../api/client", async (original) => ({
    ...(await original<typeof import("../api/client")>()),
    api: {
        GET: get,
        POST: (route: string, options: unknown) => (route === "/entries" ? list(options) : post(route, options)),
    },
}));
const virtual = vi.hoisted(() => ({
    initial: undefined as { startIndex: number; endIndex: number } | undefined,
    shift: (() => {}) as (index: number) => void,
    scroll: vi.fn(),
}));
vi.mock("@tanstack/react-virtual", async () => {
    const { useState, useRef, useMemo } = await import("react");
    return {
        useVirtualizer: (options: { count: number; estimateSize(): number }) => {
            const [range, setRange] = useState(virtual.initial);
            const current = useRef(range);
            current.current = range;
            virtual.shift = (index) => setRange({ startIndex: index, endIndex: index + 4 });
            const height = options.estimateSize();
            return useMemo(
                () => ({
                    get range() {
                        return options.count
                            ? (current.current ?? { startIndex: 0, endIndex: options.count - 1 })
                            : null;
                    },
                    scrollDirection: null,
                    measure: () => {},
                    scrollToIndex: (index: number) => {
                        virtual.scroll(index);
                        setRange((value) =>
                            value && (index < value.startIndex || index > value.endIndex)
                                ? { startIndex: index, endIndex: index + 4 }
                                : value,
                        );
                    },
                    getTotalSize: () => options.count * height,
                    getVirtualItems: () =>
                        Array.from({ length: options.count }, (_, index) => ({
                            index,
                            key: index,
                            start: index * height,
                            size: height,
                        })).filter(
                            (row) =>
                                !current.current ||
                                (row.index >= current.current.startIndex && row.index <= current.current.endIndex),
                        ),
                }),
                [options.count, height],
            );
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
/// 名前のダイアログの入力欄。
/// 応答の前に終わった Operation。
function finished(kind: string, extra: Record<string, unknown> = {}) {
    return {
        id: `done-${kind}`,
        kind,
        status: "succeeded",
        libraryId: "ops",
        processedCount: 1,
        skippedCount: 0,
        failedEntries: [],
        createdAt: "2026-10-07",
        finishedAt: "2026-10-07",
        ...extra,
    };
}
function nameInput(): HTMLInputElement | null {
    return document.querySelector<HTMLInputElement>('[role="dialog"] input[aria-label="Name"]');
}

/// 入力欄に `aria-describedby` で結ばれた文。結ばれていなければ `undefined`。
function fieldError(input: HTMLInputElement | null): string | undefined {
    expect(input).not.toBeNull();
    const id = input?.getAttribute("aria-describedby");
    return id == null ? undefined : (document.getElementById(id)?.textContent ?? undefined);
}

/// キー操作が入力欄では効かないことを確かめるための、一覧の外の入力欄。
function typingInput(host: HTMLElement): HTMLInputElement {
    const input = document.createElement("input");
    host.append(input);
    return input;
}

async function harness(view: "grid" | "list" = "grid", initial: Entry[] = []) {
    Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
    const entries: Entry[] = [...initial];
    let snapshot = 0;
    const response = (data: unknown, status = 200) => ({ data, response: new Response(null, { status }) });
    get.mockImplementation(async (route: string, options?: { params?: { query?: { path?: string } } }) => {
        if (route === "/capabilities") return FULL_LISTING_CAPABILITIES;
        if (route.endsWith("/thumbnails"))
            return { error: { code: "NotFound" }, response: new Response(null, { status: 404 }) };
        if (route === "/libraries") return response({ libraries: [{ id: "ops", name: "Ops", readonly: false }] });
        if (route === "/operations") return response({ operations: [] });
        if (route === "/folder-settings") return response({ settings: [] });
        if (route.endsWith("/metadata"))
            return response({
                entry: {
                    path: options?.params?.query?.path ?? "/",
                    name: "",
                    kind: "folder",
                    metadata: { size: 0, readonly: false },
                },
            });
        throw new Error(route);
    });
    list.mockImplementation(async (options: { body: { page: { offset?: number } } }) => {
        const offset = options.body.page.offset ?? 0;
        return entryPage("ops", entries.slice(offset, offset + 200), {
            offset,
            totalCount: entries.length,
            snapshot: String(snapshot),
        });
    });
    post.mockImplementation(async (route, options) => {
        if (route.endsWith("/delete")) {
            const paths = (options.body.targets as { path: string }[]).map((target) => target.path);
            for (let i = entries.length - 1; i >= 0; i--) if (paths.includes(entries[i]!.path)) entries.splice(i, 1);
            snapshot++;
            return response({ operation: finished("delete") }, 202);
        }
        if (route.endsWith("/move")) {
            const index = entries.findIndex((entry) => entry.path === options.body.sources[0].path);
            const changed = {
                ...entries[index]!,
                path: options.body.destination.path,
                name: options.body.destination.path.split("/").at(-1)!,
            };
            entries[index] = changed;
            snapshot++;
            return response({ operation: finished("move", { resultEntries: [changed] }) }, 202);
        }
        const path = options.body.path;
        const entry: Entry = {
            path,
            name: path.split("/").at(-1)!,
            kind: "folder",
            metadata: { size: 0, readonly: false },
        };
        entries.push(entry);
        snapshot++;
        return response({ entry }, 201);
    });
    const media = stubChangingMatchMedia();
    const restoreResize = stubResizeObserver();
    const router = await loadRouterAt("/browse/ops/empty/");
    seedPreferences(router.options.context.queryClient, {
        ...DEFAULT_PREFERENCES,
        wide: { ...DEFAULT_PREFERENCES.wide, view },
    });
    const host = document.createElement("div");
    document.body.append(host);
    const root = createRoot(host);
    await act(async () =>
        root.render(
            <QueryClientProvider client={router.options.context.queryClient}>
                <RouterProvider router={router} />
            </QueryClientProvider>,
        ),
    );
    await wait(() => {
        if (initial.length) expect(host.querySelector("[role=option]")).not.toBeNull();
        else expect(host.textContent).toContain("This folder is empty.");
    });
    const key = async (key: string, target: EventTarget = document.body, modifiers: KeyboardEventInit = {}) => {
        await act(async () => target.dispatchEvent(new KeyboardEvent("keydown", { key, bubbles: true, ...modifiers })));
    };
    const type = async (value: string) => {
        const input = nameInput()!;
        await act(async () => {
            Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(input, value);
            input.dispatchEvent(new Event("input", { bubbles: true }));
        });
        return input;
    };
    const submit = async () => {
        await act(async () =>
            document.querySelector<HTMLButtonElement>('[role="dialog"] button[type="submit"]')!.click(),
        );
    };
    const create = async () => {
        await act(async () => host.querySelector<HTMLButtonElement>('button[aria-label="New folder"]')!.click());
    };
    return {
        host,
        key,
        type,
        submit,
        create,
        navigate: async (path: string) => {
            await act(async () => router.navigate({ href: `/browse/ops${path}/` }));
        },
        resize: async (narrow: boolean) => {
            await act(async () => media.setNarrow(narrow));
        },
        dispose: async () => {
            await act(async () => root.unmount());
            host.remove();
            router.history.destroy();
            router.options.context.queryClient.clear();
            restoreResize();
            media.restore();
            get.mockReset();
            list.mockReset();
            post.mockReset();
            virtual.initial = undefined;
            virtual.scroll.mockClear();
        },
    };
}
it.each(["grid", "list"] as const)("空の %s で、ダイアログに作成先を示し、直下に作って選択を外す", async (view) => {
    const h = await harness(view);
    try {
        await h.create();
        const input = await h.type("made");
        expect(document.activeElement).toBe(input);
        expect(document.querySelector('[role="dialog"]')?.textContent).toContain("Create in: /empty");
        await h.submit();
        await wait(() => expect(document.querySelector('[role="dialog"]')).toBeNull());
        expect(post).toHaveBeenCalledOnce();
        expect(post.mock.calls[0]![1].body).toEqual({ path: "/empty/made", createParents: false });
        expect(h.host.querySelector('[role="option"][aria-selected="true"]')).toBeNull();
    } finally {
        await h.dispose();
    }
});
it("取り消すと作成せず、409 ではダイアログと入力を残す", async () => {
    const h = await harness();
    try {
        await h.create();
        const first = await h.type("cancelled");
        await h.key("Escape", first);
        await wait(() => expect(document.querySelector('[role="dialog"]')).toBeNull());
        expect(post).not.toHaveBeenCalled();
        post.mockResolvedValue({ error: { code: "Conflict" }, response: new Response(null, { status: 409 }) });
        await h.create();
        const collision = await h.type("dup");
        await h.submit();
        await wait(() => expect(post).toHaveBeenCalledOnce());
        expect(document.querySelector('[role="dialog"]')).not.toBeNull();
        expect(document.activeElement).toBe(collision);
        expect(collision.value).toBe("dup");
        await wait(() => expect(fieldError(collision)).toBe("An item with this name already exists."));
        expect(collision.getAttribute("aria-invalid")).toBe("true");
        await h.type("dup2");
        expect(fieldError(collision)).toBeUndefined();
        expect(collision.getAttribute("aria-invalid")).toBe("false");
    } finally {
        await h.dispose();
    }
});
it("使えない名前では作成のボタンを押せない", async () => {
    const h = await harness();
    try {
        await h.create();
        const submit = () => document.querySelector<HTMLButtonElement>('[role="dialog"] button[type="submit"]')!;
        expect(submit().disabled).toBe(true);
        expect(fieldError(nameInput())).toBeUndefined();
        const input = await h.type("a/b");
        expect(submit().disabled).toBe(true);
        expect(fieldError(input)).toBe("A name cannot contain “/”.");
        await h.type("..");
        expect(submit().disabled).toBe(true);
        expect(fieldError(input)).toBe("A name cannot be “.” or “..”.");
        await h.type("ok");
        expect(submit().disabled).toBe(false);
        expect(fieldError(input)).toBeUndefined();
    } finally {
        await h.dispose();
    }
});
it("物理的な KeyN で作成を始め、入力欄と alertdialog 内では始めない", async () => {
    const h = await harness();
    try {
        const modifiers = { altKey: true, shiftKey: true, code: "KeyN" };
        await h.key("˜", document.body, modifiers);
        await wait(() => expect(nameInput()).not.toBeNull());
        await h.key("Escape", nameInput()!);
        await wait(() => expect(document.querySelector('[role="dialog"]')).toBeNull());
        await h.key("N", typingInput(h.host), modifiers);
        expect(document.querySelector('[role="dialog"]')).toBeNull();
        const dialog = document.createElement("div");
        dialog.setAttribute("role", "alertdialog");
        const button = document.createElement("button");
        dialog.append(button);
        document.body.append(dialog);
        await h.key("N", button, modifiers);
        dialog.remove();
        expect(document.querySelector('[role="dialog"]')).toBeNull();
        expect(post).not.toHaveBeenCalled();
    } finally {
        await h.dispose();
    }
});
it("右クリックメニューを閉じた後も新しい名前の入力にフォーカスを置く", async () => {
    const h = await harness();
    try {
        await act(async () =>
            h.host
                .querySelector('main [data-slot="context-menu-trigger"]')!
                .dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, button: 2 })),
        );
        const menuitem = [...document.querySelectorAll<HTMLElement>('[role="menuitem"]')].find(
            (item) => item.textContent === "New folder",
        )!;
        await act(async () => menuitem.click());
        await wait(() => expect(nameInput()).not.toBeNull());
        expect(document.activeElement).toBe(nameInput());
    } finally {
        await h.dispose();
    }
});

const fileEntry: import("../library/entries").DetailedEntry = {
    name: "a.txt",
    path: "/empty/a.txt",
    kind: "file",
    metadata: { size: 1, readonly: false },
};
it.each(["grid", "list"] as const)(
    "%s の F2 で対象のパスを示し、拡張子の前を選び、同じ親で名前を変更",
    async (view) => {
        const h = await harness(view, [fileEntry]);
        try {
            await act(async () => h.host.querySelector<HTMLElement>("[role=option]")!.click());
            await h.key("F2");
            await wait(() => expect(nameInput()).not.toBeNull());
            const input = nameInput()!;
            expect([input.selectionStart, input.selectionEnd, input.value]).toEqual([0, 1, "a.txt"]);
            expect(document.querySelector('[role="dialog"]')?.textContent).toContain("Target: /empty/a.txt");
            await h.type("changed.txt");
            await h.submit();
            await wait(() => expect(document.querySelector('[role="dialog"]')).toBeNull());
            expect(post.mock.calls[0]![0]).toBe("/entries/move");
            expect(post.mock.calls[0]![1].body).toEqual({
                sources: [{ libraryId: "ops", path: "/empty/a.txt", view: "file" }],
                destination: { libraryId: "ops", path: "/empty/changed.txt" },
            });
            expect(h.host.querySelector('[role="option"][aria-selected="true"]')).toBeNull();
            expect(h.host.textContent).toContain("changed.txt");
        } finally {
            await h.dispose();
        }
    },
);
it("400 の拒否は入力欄の下に出し、403 の拒否は入力欄の下に出さない", async () => {
    const h = await harness();
    try {
        await h.create();
        const input = await h.type("bad");
        post.mockResolvedValueOnce({
            error: { code: "InvalidRequest" },
            response: new Response(null, { status: 400 }),
        });
        await h.submit();
        await wait(() => expect(fieldError(input)).toBe("This name cannot be used."));
        await h.type("locked");
        post.mockResolvedValueOnce({ error: { code: "Forbidden" }, response: new Response(null, { status: 403 }) });
        await h.submit();
        await wait(() => expect(post).toHaveBeenCalledTimes(2));
        await wait(() => expect(document.activeElement).toBe(input));
        expect(document.querySelector('[role="dialog"]')).not.toBeNull();
        expect(fieldError(input)).toBeUndefined();
    } finally {
        await h.dispose();
    }
});
it("名前の変更は、409 の後も入力を保ち、直して送り直せる", async () => {
    const h = await harness("grid", [fileEntry]);
    try {
        await act(async () =>
            h.host
                .querySelector("main [role=option]")!
                .dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, button: 2 })),
        );
        const rename = [...document.querySelectorAll<HTMLElement>('[role="menuitem"]')].find(
            (item) => item.textContent === "Rename",
        )!;
        await act(async () => rename.click());
        await wait(() => expect(nameInput()).not.toBeNull());
        const input = await h.type("conflict.txt");
        expect(document.activeElement).toBe(input);
        post.mockResolvedValueOnce({ error: { code: "Conflict" }, response: new Response(null, { status: 409 }) });
        await h.submit();
        await wait(() => expect(post).toHaveBeenCalledOnce());
        expect(document.activeElement).toBe(input);
        expect(input.value).toBe("conflict.txt");
        await wait(() => expect(fieldError(input)).toBe("An item with this name already exists."));
        await h.type("fixed.txt");
        await h.submit();
        await wait(() => expect(document.querySelector('[role="dialog"]')).toBeNull());
        expect(post).toHaveBeenCalledTimes(2);
    } finally {
        await h.dispose();
    }
});

it("Delete は確認後に混在削除を送り、ダイアログ内のキーと取消では送らない", async () => {
    const folder: Entry = { name: "dir", path: "/empty/dir", kind: "folder", metadata: { size: 0, readonly: false } };
    const h = await harness("list", [fileEntry, folder]);
    try {
        const options = h.host.querySelectorAll<HTMLElement>("[role=option]");
        await act(async () => options[0]!.click());
        await act(async () => options[1]!.dispatchEvent(new MouseEvent("click", { bubbles: true, ctrlKey: true })));
        await h.key("Backspace", document.body, { metaKey: true });
        const dialog = document.querySelector<HTMLElement>('[role="alertdialog"]')!;
        expect(dialog.textContent).toContain("2 items");
        expect(post).not.toHaveBeenCalled();
        await h.key("F2", dialog);
        await h.key("N", dialog, { altKey: true, shiftKey: true, code: "KeyN" });
        expect(nameInput()).toBeNull();
        await act(async () =>
            [...dialog.querySelectorAll<HTMLButtonElement>("button")].find((b) => b.textContent === "Cancel")!.click(),
        );
        expect(post).not.toHaveBeenCalled();
        await h.key("Delete");
        await act(async () =>
            [...document.querySelectorAll<HTMLButtonElement>('[role="alertdialog"] button')]
                .find((b) => b.textContent === "Delete")!
                .click(),
        );
        await wait(() => expect(h.host.textContent).toContain("This folder is empty."));
        expect(post.mock.calls.map(([route]) => route)).toEqual(["/entries/delete"]);
        expect(post.mock.calls[0]![1].body).toEqual({
            targets: [
                { libraryId: "ops", path: "/empty/a.txt", view: "file" },
                { libraryId: "ops", path: "/empty/dir", view: "folder" },
            ],
            recursive: true,
        });
        expect(h.host.querySelector('[role="option"][aria-selected="true"]')).toBeNull();
    } finally {
        await h.dispose();
    }
});

it("単一ファイルだけを content API の download リンクにする", async () => {
    const folder: Entry = { name: "dir", path: "/empty/dir", kind: "folder", metadata: { size: 0, readonly: false } };
    const h = await harness("list", [fileEntry, folder]);
    try {
        const options = h.host.querySelectorAll<HTMLElement>("[role=option]");
        expect(h.host.querySelector("a[download]")).toBeNull();
        await act(async () => options[0]!.click());
        expect(h.host.querySelector("a[download]")?.getAttribute("href")).toBe(
            "/api/v1/libraries/ops/entries/content?path=%2Fempty%2Fa.txt",
        );
        await act(async () => options[1]!.dispatchEvent(new MouseEvent("click", { bubbles: true, ctrlKey: true })));
        expect(h.host.querySelector("a[download]")).toBeNull();
        await act(async () => options[1]!.click());
        expect(h.host.querySelector("a[download]")).toBeNull();
    } finally {
        await h.dispose();
    }
});

it.each(["grid", "list"] as const)(
    "%s の画面外の選択を F2 で、一覧に表示されていなくても名前を変更する（400 件）",
    async (view) => {
        virtual.initial = { startIndex: 0, endIndex: 4 };
        const entries = Array.from({ length: 400 }, (_, index) => ({
            ...fileEntry,
            path: `/empty/f${index}.txt`,
            name: `f${index}.txt`,
        }));
        const h = await harness(view, entries);
        try {
            await act(async () => h.host.querySelector<HTMLElement>('[role=option][data-index="0"]')!.click());
            await act(async () => virtual.shift(300));
            await wait(() => expect(h.host.querySelector('[role=option][data-index="300"]')).not.toBeNull());
            expect(h.host.querySelector('[role=option][data-index="0"]')).toBeNull();
            await h.key("F2");
            await wait(() => expect(nameInput()).not.toBeNull());
            const input = nameInput()!;
            expect(input.value).toBe("f0.txt");
            expect(document.activeElement).toBe(input);
            await h.type("renamed-offscreen.txt");
            await h.submit();
            await wait(() => expect(post).toHaveBeenCalledOnce());
            expect(post.mock.calls[0]![1].body).toEqual({
                sources: [{ libraryId: "ops", path: "/empty/f0.txt", view: "file" }],
                destination: { libraryId: "ops", path: "/empty/renamed-offscreen.txt" },
            });
        } finally {
            await h.dispose();
        }
    },
);
it.each(["grid", "list"] as const)("%s の編集と削除確認を狭い画面への切り替えで取り消す", async (view) => {
    const h = await harness(view, [fileEntry]);
    try {
        await h.create();
        await h.type("unsent");
        await h.resize(true);
        expect(nameInput()).toBeNull();
        expect(document.querySelector("[role=alertdialog]")).toBeNull();
        expect(post).not.toHaveBeenCalled();
        await h.resize(false);
        expect(nameInput()).toBeNull();
        await act(async () => h.host.querySelector<HTMLElement>("[role=option]")!.click());
        await h.key("F2");
        await h.type("unsent.txt");
        await h.resize(true);
        expect(nameInput()).toBeNull();
        expect(post).not.toHaveBeenCalled();
        await h.resize(false);
        await act(async () => h.host.querySelector<HTMLElement>("[role=option]")!.click());
        await h.key("Delete");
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
it.each(["grid", "list"] as const)(
    "%s の選択はチェックマークを出し、切り取りは薄表示と読み上げの文言になり、入力とダイアログではコピーせず、コピーで戻す",
    async (view) => {
        const h = await harness(view, [fileEntry]);
        try {
            const option = h.host.querySelector<HTMLElement>('[role="option"]')!;
            const cutText = () => option.textContent?.includes("Cut, not yet pasted");
            expect(option.querySelector("[data-selection-check]")).toBeNull();
            await act(async () => option.click());
            // The check mark tells the selection apart without color (Web UI Design §3.2).
            expect(option.querySelector("[data-selection-check]")).not.toBeNull();
            expect(cutText()).toBe(false);
            await h.key("x", document.body, { metaKey: true });
            expect(option.style.opacity).toBe("0.4");
            expect(cutText()).toBe(true);
            expect(option.getAttribute("aria-selected")).toBe("true");
            await h.key("c", typingInput(h.host), { metaKey: true });
            expect(option.style.opacity).toBe("0.4");
            const dialog = document.createElement("div");
            dialog.setAttribute("role", "alertdialog");
            document.body.append(dialog);
            await h.key("c", document.body, { metaKey: true });
            expect(option.style.opacity).toBe("0.4");
            dialog.remove();
            await h.key("c", document.body, { ctrlKey: true });
            expect(option.style.opacity).toBe("");
            expect(cutText()).toBe(false);
            expect(post).not.toHaveBeenCalled();
        } finally {
            await h.dispose();
        }
    },
);
it.each(["cut", "copy"] as const)(
    "%s の貼り付けは確認中に再要求せず、方針付きで送り、受理後に切り取りを空にする",
    async (mode) => {
        const h = await harness("grid", [fileEntry]);
        try {
            const option = h.host.querySelector<HTMLElement>('[role="option"]')!;
            await act(async () => option.click());
            await h.key(mode === "cut" ? "x" : "c", document.body, { ctrlKey: true });
            if (mode === "cut") await h.navigate("/dest");
            await h.key("v", document.body, { ctrlKey: true });
            await wait(() => expect(document.querySelector('[role="alertdialog"]')).not.toBeNull());
            await h.key("v", document.body, { ctrlKey: true });
            expect(post).not.toHaveBeenCalled();
            const operation = {
                id: "transfer",
                kind: "copy",
                status: "pending",
                libraryId: "ops",
                destinationLibraryId: "ops",
                processedCount: 0,
                skippedCount: 0,
                failedEntries: [],
                resultEntries: [],
                createdAt: "2026-10-07",
            };
            post.mockResolvedValueOnce(
                mode === "cut"
                    ? {
                          data: { operation: finished("move", { skippedCount: 1 }) },
                          response: new Response(null, { status: 202 }),
                      }
                    : { data: { operation }, response: new Response(null, { status: 202 }) },
            );
            await act(async () =>
                [...document.querySelectorAll<HTMLButtonElement>('[role="alertdialog"] button')]
                    .find((button) => button.textContent === (mode === "cut" ? "Skip" : "Keep both"))!
                    .click(),
            );
            await wait(() => expect(post).toHaveBeenCalledOnce());
            expect(post.mock.calls[0]![0]).toBe(`/entries/${mode === "cut" ? "move" : "copy"}`);
            expect(post.mock.calls[0]![1].body).toEqual({
                sources: [{ libraryId: "ops", path: fileEntry.path, view: "file" }],
                destination: { libraryId: "ops", folderPath: mode === "cut" ? "/dest" : "/empty" },
                conflict: mode === "cut" ? "skip" : "rename",
            });
            await h.navigate("/empty");
            await wait(() => expect(h.host.querySelector<HTMLElement>('[role="option"]')!.style.opacity).toBe(""));
            if (mode === "copy") expect(h.host.querySelector('[aria-label="Activity"]')?.textContent).toContain("Copy");
            else expect(h.host.querySelector<HTMLButtonElement>('button[aria-label="Paste"]')?.disabled).toBe(true);
        } finally {
            await h.dispose();
        }
    },
);
it("混在切り取りが拒否されたら、すべての項目を切り取りのまま残す", async () => {
    const directory: Entry = {
        path: "/empty/dir",
        name: "dir",
        kind: "folder",
        metadata: { size: 0, readonly: false },
    };
    const h = await harness("grid", [fileEntry, directory]);
    try {
        const options = [...h.host.querySelectorAll<HTMLElement>('[role="option"]')];
        await act(async () => {
            options[0]!.click();
        });
        await act(async () => options[1]!.dispatchEvent(new MouseEvent("click", { bubbles: true, ctrlKey: true })));
        await h.key("x", document.body, { ctrlKey: true });
        await h.navigate("/dest");
        await h.key("v", document.body, { ctrlKey: true });
        await wait(() => expect(document.querySelector('[role="alertdialog"]')).not.toBeNull());
        post.mockResolvedValueOnce({ error: { code: "Forbidden" }, response: new Response(null, { status: 403 }) });
        await act(async () =>
            [...document.querySelectorAll<HTMLButtonElement>('[role="alertdialog"] button')]
                .find((button) => button.textContent === "Keep both")!
                .click(),
        );
        await wait(() => expect(post).toHaveBeenCalledOnce());
        expect(post.mock.calls[0]![1].body.sources.map((source: { view: string }) => source.view)).toEqual([
            "file",
            "folder",
        ]);
        await h.navigate("/empty");
        const remaining = h.host.querySelectorAll<HTMLElement>('[role="option"]');
        expect(remaining[0]!.style.opacity).toBe("0.4");
        expect(remaining[1]!.style.opacity).toBe("0.4");
    } finally {
        await h.dispose();
    }
});
it("混在 move を 1 つの要求で送り、応答の前に終わった結果はトーストで知らせる", async () => {
    const { toast } = await import("sonner");
    const success = vi.spyOn(toast, "success");
    const dir: Entry = { path: "/empty/dir", name: "dir", kind: "folder", metadata: { size: 0, readonly: false } };
    const h = await harness("grid", [fileEntry, { ...fileEntry, name: "b.txt", path: "/empty/b.txt" }, dir]);
    try {
        await h.key("a", h.host.querySelector('[role="option"]')!, { ctrlKey: true });
        await h.key("x", document.body, { ctrlKey: true });
        await h.navigate("/dest");
        await h.key("v", document.body, { ctrlKey: true });
        await wait(() => expect(document.querySelector('[role="alertdialog"]')).not.toBeNull());
        post.mockResolvedValueOnce({
            data: { operation: finished("move", { resultEntries: [dir] }) },
            response: new Response(null, { status: 202 }),
        });
        await act(async () =>
            [...document.querySelectorAll<HTMLButtonElement>('[role="alertdialog"] button')]
                .find((button) => button.textContent === "Replace")!
                .click(),
        );
        await wait(() => expect(success).toHaveBeenCalledWith("Moved."));
        expect(post).toHaveBeenCalledOnce();
        expect(post.mock.calls[0]![1].body.sources).toHaveLength(3);
    } finally {
        success.mockRestore();
        await h.dispose();
    }
});

it("読み取り専用はcutを無効にしcopyを許可する", async () => {
    const h = await harness("grid", [{ ...fileEntry, metadata: { ...fileEntry.metadata, readonly: true } }]);
    try {
        const option = h.host.querySelector<HTMLElement>('[role="option"]')!;
        await act(async () => option.click());
        await h.key("x", document.body, { ctrlKey: true });
        expect(option.style.opacity).toBe("");
        expect(h.host.querySelector<HTMLButtonElement>('button[aria-label="Paste"]')!.disabled).toBe(true);
        await act(async () => option.dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, button: 2 })));
        const cut = [...document.querySelectorAll<HTMLElement>('[role="menuitem"]')].find(
            (item) => item.textContent === "Cut",
        )!;
        const copy = [...document.querySelectorAll<HTMLElement>('[role="menuitem"]')].find(
            (item) => item.textContent === "Copy",
        )!;
        expect(cut.getAttribute("aria-disabled")).toBe("true");
        expect(copy.getAttribute("aria-disabled")).not.toBe("true");
        await act(async () => copy.click());
        expect(h.host.querySelector<HTMLButtonElement>('button[aria-label="Paste"]')!.disabled).toBe(false);
    } finally {
        await h.dispose();
    }
});
