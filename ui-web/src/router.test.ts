// @vitest-environment jsdom
import { beforeEach, describe, expect, it, vi } from "vitest";

import { LAST_FOLDER_KEY } from "./library/folderReturn";
import { loadRouterAt } from "./testing/router";

const mocks = vi.hoisted(() => ({ get: vi.fn() }));
vi.mock("./api/client", async (importOriginal) => ({
    ...(await importOriginal<typeof import("./api/client")>()),
    api: { GET: mocks.get },
}));

const libraries = (...ids: string[]) => ({
    data: { libraries: ids.map((id) => ({ id, name: id, readonly: false })) },
    response: new Response(null, { status: 200 }),
});
const found = () => ({ data: { entry: {} }, response: new Response(null, { status: 200 }) });
const failed = (status: number) => ({ error: { code: "NotFound" }, response: new Response(null, { status }) });
const saveFolder = (libraryId: string, path: string) =>
    window.localStorage.setItem(LAST_FOLDER_KEY, JSON.stringify({ libraryId, path }));

beforeEach(() => {
    window.localStorage.clear();
    mocks.get.mockReset();
    mocks.get.mockImplementation(async (path: string) =>
        path === "/libraries" ? libraries("photos", "videos") : found(),
    );
});

async function leafAt(href: string) {
    return (await loadRouterAt(href)).state.matches.at(-1);
}

describe("router", () => {
    it("matches the browse route with a nested Library-relative path", async () => {
        const match = await leafAt("/browse/photos/2024/trip");
        expect(match?.fullPath).toBe("/browse/$libraryId/$");
        expect(match?.params).toMatchObject({ libraryId: "photos", _splat: "2024/trip" });
    });

    it("matches the browse route at the Library root", async () => {
        const match = await leafAt("/browse/photos");
        expect(match?.fullPath).toBe("/browse/$libraryId/$");
        expect(match?.params).toMatchObject({ libraryId: "photos" });
    });

    it.each(["/setup", "/login"])("matches %s", async (path) => {
        expect((await leafAt(path))?.fullPath).toBe(path);
    });

    it("keeps query values as strings", async () => {
        const router = await loadRouterAt("/browse/photos/a?view=1e3");
        expect(router.state.location.search).toEqual({ view: "1e3" });
    });
});

describe("/ の復元", () => {
    it("保存が無ければ先頭の Library のルートへ置き換える", async () => {
        const router = await loadRouterAt("/");
        expect(router.state.location.pathname).toBe("/browse/photos");
        expect(router.history.length).toBe(1);
        expect(mocks.get).toHaveBeenCalledWith("/libraries");
    });

    it("保存したフォルダへ置き換える", async () => {
        saveFolder("videos", "/a/b");
        const router = await loadRouterAt("/");
        expect(router.state.location.pathname).toBe("/browse/videos/a/b");
        expect(mocks.get).toHaveBeenCalledWith(
            "/libraries/{libraryId}/entries/metadata",
            expect.objectContaining({
                params: { path: { libraryId: "videos" }, query: { path: "/a/b", view: "folder" } },
            }),
        );
    });

    it("保存した Library が無ければ先頭の Library のルートへ移る", async () => {
        saveFolder("gone", "/a");
        const router = await loadRouterAt("/");
        expect(router.state.location.pathname).toBe("/browse/photos");
        expect(mocks.get).not.toHaveBeenCalledWith("/libraries/{libraryId}/entries/metadata", expect.anything());
    });

    it("保存したフォルダが 404 なら、その Library のルートへ移る", async () => {
        saveFolder("videos", "/a/b");
        mocks.get.mockImplementation(async (path: string) =>
            path === "/libraries" ? libraries("photos", "videos") : failed(404),
        );
        const router = await loadRouterAt("/");
        expect(router.state.location.pathname).toBe("/browse/videos");
    });

    it("保存したフォルダの確認が 404 以外で失敗したら、保存した場所へ進む", async () => {
        saveFolder("videos", "/a/b");
        mocks.get.mockImplementation(async (path: string) =>
            path === "/libraries" ? libraries("photos", "videos") : failed(500),
        );
        const router = await loadRouterAt("/");
        expect(router.state.location.pathname).toBe("/browse/videos/a/b");
    });

    it("保存したフォルダの確認が通信の失敗で終わったら、保存した場所へ進む", async () => {
        saveFolder("videos", "/a/b");
        mocks.get.mockImplementation(async (path: string) => {
            if (path === "/libraries") return libraries("photos", "videos");
            throw new TypeError("network error");
        });
        const router = await loadRouterAt("/");
        expect(router.state.location.pathname).toBe("/browse/videos/a/b");
    });

    it("Library が 1 つも無ければ、/ の画面のままにする", async () => {
        mocks.get.mockImplementation(async () => libraries());
        const router = await loadRouterAt("/");
        expect(router.state.location.pathname).toBe("/");
    });

    it("Library の一覧を読めなければ、/ の画面のままにする", async () => {
        mocks.get.mockImplementation(async () => failed(500));
        const router = await loadRouterAt("/");
        expect(router.state.location.pathname).toBe("/");
    });

    it("保存した値が壊れていれば、保存が無いものとして先頭の Library へ移る", async () => {
        window.localStorage.setItem(LAST_FOLDER_KEY, "{oops");
        const router = await loadRouterAt("/");
        expect(router.state.location.pathname).toBe("/browse/photos");
    });
});

it("Unsaved Shelf の値を文字列として検証し、繰り返したキーは配列にする", async () => {
    const leaf = await leafAt(
        "/search?q=1e3&location=a&location=b%2Fc&tag=x&tag=y&flat=1&kind=image&layout=list&view=a%2Fb.png",
    );
    expect(leaf?.fullPath).toBe("/search");
    expect(leaf?.search).toEqual({
        q: "1e3",
        location: ["a", "b/c"],
        tag: ["x", "y"],
        flat: "1",
        kind: "image",
        layout: "list",
        view: "a/b.png",
    });
});

it("保存した Shelf は id と view だけを URL に持つ", async () => {
    const leaf = await leafAt("/shelves/s1?view=a%2Fb.png&q=ignored");
    expect(leaf?.fullPath).toBe("/shelves/$id");
    expect(leaf?.params).toMatchObject({ id: "s1" });
    expect(leaf?._strictSearch).toEqual({ view: "a/b.png" });
    expect((await leafAt("/shelves/s1?month=2024-05"))?._strictSearch).toEqual({ month: "2024-05" });
    expect((await leafAt("/shelves/s1?month=2024"))?._strictSearch).toEqual({});
});

describe("古い検索の URL の置き換え", () => {
    const at = async (href: string) => {
        const router = await loadRouterAt(href);
        return router.state.location.href;
    };

    it("lib と path は、その Library のその場所を起点にする", async () => {
        expect(await at("/search?lib=a&path=%2Fx&q=cat&view=a%2Fx%2Fb.png")).toBe(
            "/search?location=a%2Fx&q=cat&view=a%2Fx%2Fb.png",
        );
    });

    it("複数の lib は、それぞれのルートを起点にし、path を使わない", async () => {
        expect(await at("/search?lib=a&lib=b&path=%2Fx&rating=good")).toBe("/search?location=a&location=b&rating=good");
    });

    it("start は location に置き換え、location より前に並べる", async () => {
        expect(await at("/search?start=a%2Fx&start=b&location=c&q=cat")).toBe(
            "/search?location=a%2Fx&location=b&location=c&q=cat",
        );
        expect(await at("/search?start=a&location=a")).toBe("/search?location=a");
    });

    it("/search/{libraryId} は、その Library の path を起点にし、起点からの view を鍵へ直す", async () => {
        expect(await at("/search/photos?q=cat&path=%2Fa&flat=1&tag=x&view=b.png")).toBe(
            "/search?location=photos%2Fa&flat=1&q=cat&tag=x&view=photos%2Fa%2Fb.png",
        );
        expect(await at("/search/photos?q=cat")).toBe("/search?location=photos&q=cat");
    });

    it("q を持つフォルダ表示は、そのフォルダを起点にし、deep=1 がなければ直下だけを探す", async () => {
        expect(await at("/browse/photos/a?q=cat&view=b.png")).toBe(
            "/search?location=photos%2Fa&flat=1&q=cat&view=photos%2Fa%2Fb.png",
        );
        expect(await at("/browse/photos/a?q=cat&deep=1")).toBe("/search?location=photos%2Fa&q=cat");
    });
});

describe("古いタイムラインの URL の置き換え", () => {
    const shelves = (list: unknown) => async (path: string) =>
        path === "/libraries"
            ? libraries("photos", "videos")
            : path === "/shelves"
              ? { data: list, response: new Response(null, { status: 200 }) }
              : found();
    const at = async (href: string) => (await loadRouterAt(href)).state.location.href;

    it("/timeline は既定の Shelf へ、月と view を残して移る", async () => {
        mocks.get.mockImplementation(
            shelves({
                shelves: [{ id: "s9", name: "Mine", scope: { locations: [] }, filter: {}, display: {} }],
                defaultShelfId: "s9",
            }),
        );
        expect(await at("/timeline?month=2024-05&view=photos%2Fa.png")).toBe(
            "/shelves/s9?view=photos%2Fa.png&month=2024-05",
        );
    });

    it("既定の Shelf が示されなければ、同じ一覧の Unsaved Shelf へ移る", async () => {
        mocks.get.mockImplementation(shelves({ shelves: [] }));
        expect(await at("/timeline?month=2024-05")).toBe(
            "/search?archives=1&kind=image&kind=video&layout=timeline&month=2024-05",
        );
    });

    it("/timeline/{libraryId} は、その Library のルートの Unsaved Shelf へ移り、view に Library を付ける", async () => {
        mocks.get.mockImplementation(shelves({ shelves: [] }));
        expect(await at("/timeline/photos?month=2024-05&view=%2Fa%2Fb.png")).toBe(
            "/search?location=photos&archives=1&kind=image&kind=video&layout=timeline&view=photos%2Fa%2Fb.png&month=2024-05",
        );
    });
});
