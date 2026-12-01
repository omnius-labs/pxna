/// web が URL で表す位置。`path` は Library 相対パスで、Library のルートは `/` である。
export interface BrowseLocation {
    libraryId: string;
    path: string;
    view?: string;
    /// 開いたフォルダで選んで見せる、直下の Entry の名前。タイムラインの「フォルダで表示」が使う。
    reveal?: string;
}

/// A start of a Shelf: a Library and a Library-relative path, `/` for the root.
export interface ShelfStart {
    libraryId: string;
    path: string;
}

/// The kinds a Filter chooses among.
export type EntryKindName = "folder" | "archive" | "image" | "video" | "other";
export const ENTRY_KIND_NAMES: readonly EntryKindName[] = ["folder", "archive", "image", "video", "other"];

/// How a listing arranges its Entries.
export type ShelfLayout = "grid" | "list" | "timeline";

/// An Unsaved Shelf as its `/search` URL carries it.
export interface UnsavedShelfLocation {
    /// The starts, in the order given. Absent means the root of every Library, Libraries added later included.
    starts?: readonly ShelfStart[];
    /// The excluded places, in the order given. Nothing under them is read.
    excludes?: readonly ShelfStart[];
    /// Do not read the descendants of the starts.
    flat?: boolean;
    /// Also read the insides of archives found under the starts.
    archives?: boolean;
    query?: string;
    /// The rating filter. `none` chooses unrated images and videos.
    rating?: RatingFilter;
    /// Entries with all of these tags match.
    tags: readonly string[];
    /// The kinds. Absent means the default of a listing.
    kinds?: readonly EntryKindName[];
    /// Absent means the display preferences decide.
    layout?: ShelfLayout;
    /// The Entry open in the viewer, as the Library id followed by the Library-relative path without the leading `/`.
    view?: string;
    /// In the timeline Layout, the month being viewed (`YYYY-MM`).
    month?: string;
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
    const search = params.size === 0 ? "" : `?${params.toString()}`;
    return `/browse/${segments.join("/")}${search}`;
}

/// ルータが復号したパスとクエリから位置を作る。
export function browseLocation(
    libraryId: string,
    splat: string | undefined,
    search: { view?: string; reveal?: string },
): BrowseLocation {
    const location: BrowseLocation = { libraryId, path: joinPath(pathSegments(splat ?? "")) };
    if (search.view !== undefined) location.view = search.view;
    if (search.reveal !== undefined) location.reveal = search.reveal;
    return location;
}

/// The query value of a start: the Library id followed by the Library-relative path without the leading `/`.
export function startParam(start: ShelfStart): string {
    return [start.libraryId, ...pathSegments(start.path)].join("/");
}

/// Reads a start from its query value. An empty value names no start.
export function parseStartParam(value: string): ShelfStart | undefined {
    const [libraryId, ...segments] = pathSegments(value);
    return libraryId === undefined ? undefined : { libraryId, path: joinPath(segments) };
}

/// The URL of an Unsaved Shelf. With no starts, conditions, Layout, or viewer, it carries no query.
export function unsavedShelfHref(location: UnsavedShelfLocation): string {
    const params = new URLSearchParams();
    for (const start of location.starts ?? []) params.append("start", startParam(start));
    for (const place of location.excludes ?? []) params.append("exclude", startParam(place));
    if (location.flat) params.set("flat", "1");
    if (location.archives) params.set("archives", "1");
    const query = location.query?.trim();
    if (query) params.set("q", query);
    if (location.rating !== undefined) params.set("rating", location.rating);
    for (const tag of location.tags) if (tag.trim()) params.append("tag", tag.trim());
    for (const kind of location.kinds ?? []) params.append("kind", kind);
    if (location.layout !== undefined) params.set("layout", location.layout);
    if (location.view !== undefined) params.set("view", location.view);
    if (location.month !== undefined && isMonth(location.month)) params.set("month", location.month);
    const search = params.size === 0 ? "" : `?${params.toString()}`;
    return `/search${search}`;
}

/// クエリの値。繰り返したキーは配列になる。
export type SearchParam = string | readonly string[] | undefined;

/// 繰り返したキーも 1 つだけのキーも、値の配列にそろえる。
export function paramList(value: SearchParam): string[] {
    return value === undefined ? [] : typeof value === "string" ? [value] : [...value];
}

/// The query keys of an Unsaved Shelf.
export const UNSAVED_SHELF_KEYS = [
    "start",
    "exclude",
    "flat",
    "archives",
    "q",
    "rating",
    "tag",
    "kind",
    "layout",
    "view",
    "month",
] as const;
export type UnsavedShelfQuery = Partial<Record<(typeof UNSAVED_SHELF_KEYS)[number], SearchParam>>;

function isLayout(value: string | undefined): value is ShelfLayout {
    return value === "grid" || value === "list" || value === "timeline";
}

/// Reads an Unsaved Shelf from the query the router decoded. Empty and repeated values are dropped, and unknown values are ignored.
export function unsavedShelfLocation(search: UnsavedShelfQuery): UnsavedShelfLocation {
    const single = (value: SearchParam) => paramList(value).at(-1);
    const places = (values: SearchParam): ShelfStart[] => {
        const seen = new Set<string>();
        const found: ShelfStart[] = [];
        for (const value of paramList(values)) {
            const place = parseStartParam(value);
            if (place === undefined) continue;
            const key = startParam(place);
            if (seen.has(key)) continue;
            seen.add(key);
            found.push(place);
        }
        return found;
    };
    const starts = places(search.start);
    const excludes = places(search.exclude);
    const location: UnsavedShelfLocation = {
        tags: [
            ...new Set(
                paramList(search.tag)
                    .map((tag) => tag.trim())
                    .filter((tag) => tag !== ""),
            ),
        ],
    };
    if (starts.length > 0) location.starts = starts;
    if (excludes.length > 0) location.excludes = excludes;
    if (single(search.flat) === "1") location.flat = true;
    if (single(search.archives) === "1") location.archives = true;
    const query = single(search.q)?.trim();
    if (query) location.query = query;
    const rating = parseRatingFilter(single(search.rating));
    if (rating !== undefined) location.rating = rating;
    const kinds = ENTRY_KIND_NAMES.filter((kind) => paramList(search.kind).includes(kind));
    if (kinds.length > 0) location.kinds = kinds;
    const layout = single(search.layout);
    if (isLayout(layout)) location.layout = layout;
    const view = single(search.view);
    if (view !== undefined) location.view = view;
    const month = single(search.month);
    if (month !== undefined && isMonth(month)) location.month = month;
    return location;
}

/// An Unsaved Shelf over every Library with no conditions.
export const EMPTY_UNSAVED_SHELF: UnsavedShelfLocation = { tags: [] };

/// The URL of a saved Shelf. Its conditions are the daemon's, so only the node, the viewer and, in the timeline Layout, the month are in the query.
/// The node is a folder or an archive of the Shelf's tree, which lists from itself with the Shelf's conditions.
export function shelfHref(id: string, view?: string, month?: string, node?: ShelfStart): string {
    const params = new URLSearchParams();
    if (node !== undefined) params.set("node", startParam(node));
    if (view !== undefined) params.set("view", view);
    if (month !== undefined && isMonth(month)) params.set("month", month);
    const search = params.size === 0 ? "" : `?${params.toString()}`;
    return `/shelves/${encodeURIComponent(id)}${search}`;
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
