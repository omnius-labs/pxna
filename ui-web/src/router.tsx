import type { QueryClient } from "@tanstack/react-query";
import {
    createRootRouteWithContext,
    createRoute,
    createRouter,
    Outlet,
    type RouterHistory,
    redirect,
} from "@tanstack/react-router";

import { ApiError } from "./api/client";
import { currentUserQuery, fetchSetupInitialized } from "./auth/session";
import { AuthedOutlet } from "./components/PreferencesGate";
import { lastFolderLocation } from "./library/folderReturn";
import { folderQuery, librariesQuery } from "./library/queries";
import { shelfToOpen } from "./library/shelfReturn";
import { shelvesQuery } from "./library/shelves";
import {
    browseHref,
    isMonth,
    joinPath,
    paramList,
    parseStartParam,
    pathSegments,
    type RatingFilter,
    type SearchParam,
    type ShelfStart,
    shelfHref,
    UNSAVED_SHELF_KEYS,
    type UnsavedShelfQuery,
    unsavedShelfHref,
    unsavedShelfLocation,
} from "./location";
import { BrowsePage } from "./pages/BrowsePage";
import { HomePage } from "./pages/HomePage";
import { LoginPage } from "./pages/LoginPage";
import { SetupPage } from "./pages/SetupPage";
import { SavedShelfPage, ShelvesPage, UnsavedShelfPage } from "./pages/ShelfPage";

export interface RouterContext {
    queryClient: QueryClient;
}

/// クエリの値はすべて文字列として扱う。既定の解釈は値を JSON として読むので、`1e3` という名前が数値になる。
/// 繰り返したキーは、現れた順の配列にする。
function parseSearch(searchStr: string): Record<string, string | string[]> {
    const search: Record<string, string | string[]> = {};
    for (const [key, value] of new URLSearchParams(searchStr)) {
        const previous = search[key];
        search[key] = previous === undefined ? value : [...paramList(previous), value];
    }
    return search;
}

function stringifySearch(search: Record<string, unknown>): string {
    const params = new URLSearchParams();
    for (const [key, value] of Object.entries(search)) {
        if (typeof value === "string") {
            params.set(key, value);
        } else if (Array.isArray(value)) {
            for (const item of value) if (typeof item === "string") params.append(key, item);
        }
    }
    const searchStr = params.toString();
    return searchStr === "" ? "" : `?${searchStr}`;
}

/// 1 つだけの値。繰り返したキーは、最後の値を使う。
function optionalString(value: unknown): string | undefined {
    if (Array.isArray(value)) return optionalString(value.at(-1));
    return typeof value === "string" ? value : undefined;
}

/// 繰り返してよい値。
function optionalParam(value: unknown): SearchParam {
    if (typeof value === "string") return value;
    if (Array.isArray(value)) {
        const items = value.filter((item): item is string => typeof item === "string");
        return items.length > 0 ? items : undefined;
    }
    return undefined;
}

/// 起点からの相対パスだった、旧来の検索の `view` を、Library を含む鍵（先頭の `/` を除く）へ直す。
function legacySearchView(libraryId: string, start: string, view: string | undefined): string | undefined {
    return view === undefined ? undefined : [libraryId, ...pathSegments(start), ...pathSegments(view)].join("/");
}

const rootRoute = createRootRouteWithContext<RouterContext>()({
    component: Outlet,
});

/// セッションがなければ、オーナーが未登録なら初期セットアップ、登録済みならログインへ移し、済んだら元の URL へ戻す。
const authedRoute = createRoute({
    getParentRoute: () => rootRoute,
    id: "authed",
    beforeLoad: async ({ context, location }) => {
        try {
            await context.queryClient.ensureQueryData(currentUserQuery);
        } catch (error) {
            if (!(error instanceof ApiError && error.unauthorized)) {
                throw error;
            }
            const initialized = await fetchSetupInitialized();
            throw redirect({ to: initialized ? "/login" : "/setup", search: { redirect: location.href } });
        }
    },
    component: AuthedOutlet,
});

/// 最後に開いたフォルダへ移す。保存が無ければ先頭の Library のルートへ移す。
/// Library を 1 つも読めないときは、この画面を出したままツリーの読み込み失敗に任せる。
const homeRoute = createRoute({
    getParentRoute: () => authedRoute,
    path: "/",
    beforeLoad: async ({ context }) => {
        const saved = lastFolderLocation();
        const libraries = await context.queryClient
            .fetchQuery({ ...librariesQuery, retry: false })
            .catch(() => undefined);
        const first = libraries?.[0];
        if (first === undefined) {
            return;
        }
        if (saved === undefined || !libraries?.some((library) => library.id === saved.libraryId)) {
            throw redirect({ href: browseHref({ libraryId: first.id, path: "/" }), replace: true });
        }
        // 消えたフォルダへ移ると読み込み失敗の画面になるので、`/` のときだけ存在を確かめる。
        // 404 だけを Library のルートへ戻し、一時的な失敗では保存した場所へ進む。
        if (saved.path !== "/") {
            try {
                await context.queryClient.fetchQuery({ ...folderQuery(saved.libraryId, saved.path), retry: false });
            } catch (error) {
                if (error instanceof ApiError && error.status === 404) {
                    throw redirect({ href: browseHref({ libraryId: saved.libraryId, path: "/" }), replace: true });
                }
            }
        }
        throw redirect({ href: browseHref(saved), replace: true });
    },
    component: HomePage,
});

// Library 相対パスは splat に入る。Library のルートでは splat が空になる。
const browseRoute = createRoute({
    getParentRoute: () => authedRoute,
    path: "browse/$libraryId/$",
    validateSearch: (
        search: Record<string, unknown>,
    ): { q?: string; deep?: string; view?: string; reveal?: string } => {
        const view = optionalString(search.view);
        const q = optionalString(search.q);
        const reveal = optionalString(search.reveal);
        return {
            ...(q === undefined ? {} : { q }),
            ...(search.deep === "1" ? { deep: "1" } : {}),
            ...(view === undefined ? {} : { view }),
            ...(reveal === undefined ? {} : { reveal }),
        };
    },
    // An old search URL (`q` and `deep=1`) is replaced with an Unsaved Shelf whose start is that folder.
    beforeLoad: ({ params, search }) => {
        const q = search.q?.trim();
        if (!q) return;
        const path = joinPath(pathSegments(params._splat ?? ""));
        throw redirect({
            href: unsavedShelfHref({
                starts: [{ libraryId: params.libraryId, path }],
                query: q,
                flat: search.deep !== "1",
                tags: [],
                view: legacySearchView(params.libraryId, path, search.view),
            }),
            replace: true,
        });
    },
    component: BrowsePage,
});

type ShelfQuery = UnsavedShelfQuery & { lib?: SearchParam; path?: SearchParam };

/// Keeps the query keys of an Unsaved Shelf and the `lib` and `path` of the earlier search URL, every value as a string or a list of strings.
function shelfQuery(search: Record<string, unknown>): ShelfQuery {
    const result: ShelfQuery = {};
    for (const key of [...UNSAVED_SHELF_KEYS, "lib", "path"] as const) {
        const value = optionalParam(search[key]);
        if (value !== undefined) result[key] = typeof value === "string" ? value : [...value];
    }
    return result;
}

/// The starts of the earlier search URL: each `lib` at `path` when one Library was named, or at its root.
function legacyStarts(lib: SearchParam, path: SearchParam): ShelfStart[] {
    const libraryIds = [...new Set(paramList(lib).filter((id) => id !== ""))];
    const start = joinPath(pathSegments(paramList(path).at(-1) ?? ""));
    return libraryIds.map((libraryId) => ({ libraryId, path: libraryIds.length === 1 ? start : "/" }));
}

const searchRoute = createRoute({
    getParentRoute: () => authedRoute,
    path: "search",
    validateSearch: shelfQuery,
    // The earlier search URL named Libraries with `lib` and one start with `path`; they become `start`.
    beforeLoad: ({ search }) => {
        if (search.lib === undefined && search.path === undefined) return;
        const { lib, path, ...rest } = search;
        const location = unsavedShelfLocation(rest);
        const starts = [...legacyStarts(lib, path), ...(location.starts ?? [])];
        throw redirect({
            href: unsavedShelfHref({ ...location, ...(starts.length === 0 ? {} : { starts }) }),
            replace: true,
        });
    },
    component: UnsavedShelfPage,
});

/// The Shelf tab's entrance, as `/` is the Library tab's: it opens the Shelf last opened, or else the default Shelf, or else the first Shelf.
/// With no Shelf, or when the list cannot be read, it shows the Shelf tab with an empty listing, and the list shows the failure.
const shelvesRoute = createRoute({
    getParentRoute: () => authedRoute,
    path: "shelves",
    beforeLoad: async ({ context }) => {
        const list = await context.queryClient.fetchQuery({ ...shelvesQuery, retry: false }).catch(() => undefined);
        const id = list === undefined ? undefined : shelfToOpen(list);
        if (id !== undefined) throw redirect({ href: shelfHref(id), replace: true });
    },
    component: ShelvesPage,
});

const shelfRoute = createRoute({
    getParentRoute: () => authedRoute,
    path: "shelves/$id",
    validateSearch: (search: Record<string, unknown>): { node?: string; view?: string; month?: string } => {
        const node = optionalString(search.node);
        const view = optionalString(search.view);
        const month = optionalString(search.month);
        return {
            ...(node === undefined || parseStartParam(node) === undefined ? {} : { node }),
            ...(view === undefined ? {} : { view }),
            ...(month === undefined || !isMonth(month) ? {} : { month }),
        };
    },
    component: SavedShelfPage,
});

/// The search URL from when search was per Library. It becomes an Unsaved Shelf whose start is that Library's root, or the `path` it named, and a `view` relative to the start becomes a key.
const legacySearchRoute = createRoute({
    getParentRoute: () => authedRoute,
    path: "search/$libraryId",
    validateSearch: (search: Record<string, unknown>) => ({
        q: optionalString(search.q),
        path: optionalString(search.path),
        flat: optionalString(search.flat),
        rating: optionalString(search.rating),
        tag: optionalString(search.tag),
        view: optionalString(search.view),
    }),
    beforeLoad: ({ params, search }) => {
        const path = joinPath(pathSegments(search.path ?? ""));
        const rating = search.rating;
        throw redirect({
            href: unsavedShelfHref({
                starts: [{ libraryId: params.libraryId, path }],
                query: search.q,
                flat: search.flat === "1",
                rating:
                    rating === "good" || rating === "bad" || rating === "none" ? (rating as RatingFilter) : undefined,
                tags: search.tag?.trim() ? [search.tag.trim()] : [],
                view: legacySearchView(params.libraryId, path, search.view),
            }),
            replace: true,
        });
    },
});

const timelineSearch = (search: Record<string, unknown>): { month?: string; view?: string } => {
    const month = optionalString(search.month);
    const view = optionalString(search.view);
    return { ...(month === undefined ? {} : { month }), ...(view === undefined ? {} : { view }) };
};

/// The listing the timeline showed: images and videos with the insides of archives, in the timeline Layout, over the given starts or every Library.
function timelineShelf(search: { month?: string; view?: string }, starts?: ShelfStart[]) {
    return unsavedShelfHref({
        ...(starts === undefined ? {} : { starts }),
        archives: true,
        tags: [],
        kinds: ["image", "video"],
        layout: "timeline",
        ...(search.month === undefined ? {} : { month: search.month }),
        ...(search.view === undefined ? {} : { view: search.view }),
    });
}

/// The URL of the timeline screen. It becomes the default Shelf, keeping `month` and `view`, or, when the list of Shelves names none, an Unsaved Shelf of the same listing.
const timelineRoute = createRoute({
    getParentRoute: () => authedRoute,
    path: "timeline",
    validateSearch: timelineSearch,
    beforeLoad: async ({ context, search }) => {
        const list = await context.queryClient.fetchQuery(shelvesQuery).catch(() => undefined);
        const id = list?.defaultShelfId;
        throw redirect({
            href: id === undefined ? timelineShelf(search) : shelfHref(id, search.view, search.month),
            replace: true,
        });
    },
});

/// The timeline URL from when the timeline was per Library. It becomes an Unsaved Shelf of that Library's root with the same listing, keeping `month` and putting the Library in front of the Library-relative `view`.
const legacyTimelineRoute = createRoute({
    getParentRoute: () => authedRoute,
    path: "timeline/$libraryId",
    validateSearch: timelineSearch,
    beforeLoad: ({ params, search }) => {
        throw redirect({
            href: timelineShelf(
                {
                    month: search.month,
                    view:
                        search.view === undefined
                            ? undefined
                            : [params.libraryId, ...pathSegments(search.view)].join("/"),
                },
                [{ libraryId: params.libraryId, path: "/" }],
            ),
            replace: true,
        });
    },
});

const redirectSearch = (search: Record<string, unknown>): { redirect?: string } => {
    const target = optionalString(search.redirect);
    return target === undefined ? {} : { redirect: target };
};

const setupRoute = createRoute({
    getParentRoute: () => rootRoute,
    path: "setup",
    validateSearch: redirectSearch,
    component: SetupPage,
});

const loginRoute = createRoute({
    getParentRoute: () => rootRoute,
    path: "login",
    validateSearch: redirectSearch,
    component: LoginPage,
});

const routeTree = rootRoute.addChildren([
    authedRoute.addChildren([
        homeRoute,
        browseRoute,
        searchRoute,
        shelvesRoute,
        shelfRoute,
        legacySearchRoute,
        timelineRoute,
        legacyTimelineRoute,
    ]),
    setupRoute,
    loginRoute,
]);

/// `isServer` は、DOM のないテストの環境でもブラウザと同じく redirect で画面を移すために渡す。
export function createAppRouter(queryClient: QueryClient, history?: RouterHistory, isServer?: boolean) {
    return createRouter({ routeTree, history, context: { queryClient }, parseSearch, stringifySearch, isServer });
}

declare module "@tanstack/react-router" {
    interface Register {
        router: ReturnType<typeof createAppRouter>;
    }
}
