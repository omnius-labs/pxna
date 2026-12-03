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
    paramList,
    parseLocationParam,
    SEARCH_KEYS,
    type SearchParam,
    type SearchQuery,
    shelfHref,
} from "./location";
import { BrowsePage } from "./pages/BrowsePage";
import { HomePage } from "./pages/HomePage";
import { LoginPage } from "./pages/LoginPage";
import { SetupPage } from "./pages/SetupPage";
import { SavedShelfPage, ShelvesPage } from "./pages/ShelfPage";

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

/// The queries of a search, each as a string or a list of strings. A Shelf's URL carries the first four only; the other two are read in folder view.
function searchQuery(search: Record<string, unknown>, keys: readonly (typeof SEARCH_KEYS)[number][]): SearchQuery {
    const result: SearchQuery = {};
    for (const key of keys) {
        const value = optionalParam(search[key]);
        if (value !== undefined) result[key] = typeof value === "string" ? value : [...value];
    }
    return result;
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
// The search of folder view is in the query beside `view` and `reveal`.
const browseRoute = createRoute({
    getParentRoute: () => authedRoute,
    path: "browse/$libraryId/$",
    validateSearch: (search: Record<string, unknown>): { view?: string; reveal?: string } & SearchQuery => {
        const view = optionalString(search.view);
        const reveal = optionalString(search.reveal);
        return {
            ...searchQuery(search, SEARCH_KEYS),
            ...(view === undefined ? {} : { view }),
            ...(reveal === undefined ? {} : { reveal }),
        };
    },
    component: BrowsePage,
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
    validateSearch: (
        search: Record<string, unknown>,
    ): { node?: string; view?: string; month?: string } & SearchQuery => {
        const node = optionalString(search.node);
        const view = optionalString(search.view);
        const month = optionalString(search.month);
        return {
            ...searchQuery(search, ["q", "rating", "tag", "kind"]),
            ...(node === undefined || parseLocationParam(node) === undefined ? {} : { node }),
            ...(view === undefined ? {} : { view }),
            ...(month === undefined || !isMonth(month) ? {} : { month }),
        };
    },
    component: SavedShelfPage,
});

/// A path that no route knows opens `/`, which opens the folder last opened.
const unknownRoute = createRoute({
    getParentRoute: () => rootRoute,
    path: "$",
    beforeLoad: () => {
        throw redirect({ to: "/", replace: true });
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
    authedRoute.addChildren([homeRoute, browseRoute, shelvesRoute, shelfRoute]),
    setupRoute,
    loginRoute,
    unknownRoute,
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
