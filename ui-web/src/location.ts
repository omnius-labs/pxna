/// web が URL で表す位置。`path` は Library 相対パスで、Library のルートは `/` である。
export interface BrowseLocation {
    libraryId: string;
    path: string;
    view?: string;
    /// 開いたフォルダで選んで見せる、直下の Entry の名前。タイムラインの「フォルダで表示」が使う。
    reveal?: string;
    /// The search bar's conditions on this folder. Absent when the URL has none of the search queries.
    search?: SearchConditions;
}

/// A location of a Shelf: a Library and a Library-relative path, `/` for the root.
export interface ShelfLocation {
    libraryId: string;
    path: string;
}

/// The kinds a Filter chooses among.
export type EntryKindName = "folder" | "archive" | "image" | "video" | "other";
export const ENTRY_KIND_NAMES: readonly EntryKindName[] = ["folder", "archive", "image", "video", "other"];

/// How a listing arranges its Entries.
export type ShelfLayout = "grid" | "list" | "timeline";

/// The conditions of a Shelf as the conditions panel edits them: its locations, exclusion patterns, and Shelf filter.
export interface ShelfConditions {
    /// The locations, in the order given. Absent means the root of every Library, Libraries added later included.
    locations?: readonly ShelfLocation[];
    /// The exclusion patterns, in the order given.
    excludePatterns?: readonly string[];
    /// The rating filter. `none` chooses unrated images and videos.
    rating?: RatingFilter;
    /// Entries with all of these tags match.
    tags: readonly string[];
    /// The kinds. Absent means the default of a listing.
    kinds?: readonly EntryKindName[];
}

/// The conditions of the search bar. `flat` and `archives` are used in folder view, and `archives` also in a normal Shelf.
export interface SearchConditions {
    query?: string;
    rating?: RatingFilter;
    tags: readonly string[];
    kinds?: readonly EntryKindName[];
    flat?: boolean;
    archives?: boolean;
}

/// 評価での絞り込みの値。
export type RatingFilter = "good" | "bad" | "none";

/// クエリの文字列が評価の絞り込みの値ならその値、そうでなければ `undefined`。
export function parseRatingFilter(value: unknown): RatingFilter | undefined {
    return value === "good" || value === "bad" || value === "none" ? value : undefined;
}

/// Entry の所在。Library の id と Library 相対パスの組である。
export interface EntryAddress {
    libraryId: string;
    path: string;
}

/// Library を横断する範囲（タイムラインと検索）。Library の id に使えない文字なので、どの Library の id とも重ならない。
/// この範囲の Entry の path は、`scopedKey` が作る鍵である。
export const CROSS_LIBRARY_SCOPE = "*";

/// Library を横断する範囲の Entry の鍵。先頭の `/` の後に Library の id と Library 相対パスを続ける。
/// Library の id は `/` を含まないので、2 つ目の `/` から後が Library 相対パスである。
export function scopedKey(libraryId: string, path: string): string {
    return `/${libraryId}${path}`;
}

/// 範囲（Library の id か `CROSS_LIBRARY_SCOPE`）と、その範囲での path から、Entry の所在を求める。
export function entryAddress(scope: string, path: string): EntryAddress {
    if (scope !== CROSS_LIBRARY_SCOPE) return { libraryId: scope, path };
    const slash = path.indexOf("/", 1);
    return slash < 0
        ? { libraryId: path.slice(1), path: "/" }
        : { libraryId: path.slice(1, slash), path: path.slice(slash) };
}

/// 範囲での path を、Library ごとの Library 相対パスに分ける。タイムラインの選択は、複数の Library にまたがる。
export function groupByLibrary<T>(scope: string, items: ReadonlyMap<string, T>): Map<string, Map<string, T>> {
    const groups = new Map<string, Map<string, T>>();
    for (const [scopedPath, item] of items) {
        const { libraryId, path } = entryAddress(scope, scopedPath);
        let group = groups.get(libraryId);
        if (!group) {
            group = new Map();
            groups.set(libraryId, group);
        }
        group.set(path, item);
    }
    return groups;
}

/// Library 相対パスをセグメントに分ける。空のセグメントは捨てる。
export function pathSegments(path: string): string[] {
    return path.split("/").filter((segment) => segment.length > 0);
}

export function joinPath(segments: readonly string[]): string {
    return `/${segments.join("/")}`;
}

/// 起点のフォルダから Entry への相対パス。直下なら名前と同じになる。
export function relativePath(base: string, entryPath: string): string {
    return pathSegments(entryPath).slice(pathSegments(base).length).join("/");
}

/// セグメントごとに percent-encode し、名前の `#`、`?`、`%` を URL の区切りと取り違えない。
export function browseHref(location: BrowseLocation): string {
    const segments = [location.libraryId, ...pathSegments(location.path)].map(encodeURIComponent);
    const params = new URLSearchParams();
    if (location.view !== undefined) params.set("view", location.view);
    if (location.reveal !== undefined) params.set("reveal", location.reveal);
    appendSearch(params, location.search, "folder");
    const search = params.size === 0 ? "" : `?${params.toString()}`;
    return `/browse/${segments.join("/")}${search}`;
}

/// ルータが復号したパスとクエリから位置を作る。
export function browseLocation(
    libraryId: string,
    splat: string | undefined,
    search: { view?: string; reveal?: string } & SearchQuery,
): BrowseLocation {
    const location: BrowseLocation = { libraryId, path: joinPath(pathSegments(splat ?? "")) };
    if (search.view !== undefined) location.view = search.view;
    if (search.reveal !== undefined) location.reveal = search.reveal;
    const conditions = searchConditions(search, "folder");
    if (conditions !== undefined) location.search = conditions;
    return location;
}

/// The query value of a location: the Library id followed by the Library-relative path without the leading `/`.
export function locationParam(location: ShelfLocation): string {
    return [location.libraryId, ...pathSegments(location.path)].join("/");
}

/// Reads a location from its query value. An empty value names no location.
export function parseLocationParam(value: string): ShelfLocation | undefined {
    const [libraryId, ...segments] = pathSegments(value);
    return libraryId === undefined ? undefined : { libraryId, path: joinPath(segments) };
}

/// クエリの値。繰り返したキーは配列になる。
export type SearchParam = string | readonly string[] | undefined;

/// 繰り返したキーも 1 つだけのキーも、値の配列にそろえる。
export function paramList(value: SearchParam): string[] {
    return value === undefined ? [] : typeof value === "string" ? [value] : [...value];
}

/// The query keys of a search. `flat` belongs to folder view, and `archives` to folder view and a normal Shelf.
export const SEARCH_KEYS = ["q", "rating", "tag", "kind", "flat", "archives"] as const;
export type SearchQuery = Partial<Record<(typeof SEARCH_KEYS)[number], SearchParam>>;

/// The keys that a search in a normal Shelf's URL carries.
const NORMAL_SHELF_SEARCH_KEYS = ["q", "rating", "tag", "kind", "archives"] as const;
/// The keys that a search in a timeline Shelf's URL carries.
const TIMELINE_SHELF_SEARCH_KEYS = ["q", "rating", "tag", "kind"] as const;

/// How the search bar is used: in folder view, in a normal Shelf, or in a timeline Shelf.
export type SearchPlace = "folder" | "normalShelf" | "timelineShelf";

/// Appends the queries of a search to `params`, leaving out what is empty. `flat` is written in folder view only, and `archives` in folder view and a normal Shelf.
function appendSearch(params: URLSearchParams, search: SearchConditions | undefined, place: SearchPlace) {
    if (search === undefined) return;
    if (place === "folder" && search.flat) params.set("flat", "1");
    if (place !== "timelineShelf" && search.archives) params.set("archives", "1");
    const query = search.query?.trim();
    if (query) params.set("q", query);
    if (search.rating !== undefined) params.set("rating", search.rating);
    for (const tag of search.tags) if (tag.trim()) params.append("tag", tag.trim());
    for (const kind of search.kinds ?? []) params.append("kind", kind);
}

/// Reads the search from the query the router decoded. Empty and repeated values are dropped, and unknown values are ignored.
/// `undefined` means the URL has none of the search's queries, so the bar is not open for it; a search whose values are all dropped is an open bar with no condition.
export function searchConditions(query: SearchQuery, place: SearchPlace): SearchConditions | undefined {
    const keys: readonly (keyof SearchQuery)[] =
        place === "folder"
            ? SEARCH_KEYS
            : place === "normalShelf"
              ? NORMAL_SHELF_SEARCH_KEYS
              : TIMELINE_SHELF_SEARCH_KEYS;
    if (keys.every((key) => query[key] === undefined)) return undefined;
    const single = (value: SearchParam) => paramList(value).at(-1);
    const search: SearchConditions = {
        tags: [
            ...new Set(
                paramList(query.tag)
                    .map((tag) => tag.trim())
                    .filter((tag) => tag !== ""),
            ),
        ],
    };
    const text = single(query.q)?.trim();
    if (text) search.query = text;
    const rating = parseRatingFilter(single(query.rating));
    if (rating !== undefined) search.rating = rating;
    const kinds = ENTRY_KIND_NAMES.filter((kind) => paramList(query.kind).includes(kind));
    if (kinds.length > 0) search.kinds = kinds;
    if (place === "folder" && single(query.flat) === "1") search.flat = true;
    if (place !== "timelineShelf" && single(query.archives) === "1") search.archives = true;
    return search;
}

/// The URL of a saved Shelf. Its conditions are the daemon's, so only the node, the viewer, the month in the timeline Layout, and a search are in the query.
/// The node is a folder or an archive of the Shelf's tree, which lists from itself with the Shelf's conditions.
export function shelfHref(
    id: string,
    view?: string,
    month?: string,
    node?: ShelfLocation,
    search?: SearchConditions,
): string {
    const params = new URLSearchParams();
    if (node !== undefined) params.set("node", locationParam(node));
    if (view !== undefined) params.set("view", view);
    if (month !== undefined && isMonth(month)) params.set("month", month);
    appendSearch(params, search, "normalShelf");
    const query = params.size === 0 ? "" : `?${params.toString()}`;
    return `/shelves/${encodeURIComponent(id)}${query}`;
}

/// ログインの後に戻る先として受け付ける URL。別のオリジンへ移す値は受け付けない。
export function safeRedirect(redirect: string | undefined): string {
    if (
        redirect === undefined ||
        !redirect.startsWith("/") ||
        redirect.startsWith("//") ||
        redirect.startsWith("/\\")
    ) {
        return "/";
    }
    return redirect;
}

/// `YYYY-MM` の形で、月が 01 から 12 か。
export function isMonth(value: string): boolean {
    return /^\d{4}-(0[1-9]|1[0-2])$/.test(value);
}

/// タイムラインで開いた Entry の鍵（先頭の `/` を除く）から、鍵へ戻す。
export function viewKey(view: string): string {
    return joinPath(pathSegments(view));
}

/// Library 相対パスの親フォルダ。Library のルート直下の Entry の親は `/` である。
export function parentPath(path: string): string {
    return joinPath(pathSegments(path).slice(0, -1));
}
