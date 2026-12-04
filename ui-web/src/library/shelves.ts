import { type QueryClient, queryOptions } from "@tanstack/react-query";

import { api, unwrap } from "../api/client";
import type { components } from "../api/schema";
import {
    ENTRY_KIND_NAMES,
    type EntryKindName,
    type SearchConditions,
    type ShelfConditions,
    type ShelfLayout,
    type ShelfLocation,
} from "../location";
import type { Preferences, SortPreference } from "./preferences";

export type Shelf = components["schemas"]["Shelf"];
export type EntryScope = components["schemas"]["EntryScope"];
export type EntryFilter = components["schemas"]["EntryFilter"];
export type ShelfScope = components["schemas"]["ShelfScope"];
export type ShelfFilter = components["schemas"]["ShelfFilter"];
export type DisplayValues = components["schemas"]["DisplayValues"];
type ThumbnailShape = components["schemas"]["ThumbnailShape"];

export type ShelfType = components["schemas"]["ShelfType"];

/// The six exclusion patterns that a new Shelf starts with.
export const DEFAULT_EXCLUDE_PATTERNS: readonly string[] = [
    "**/@eaDir/**",
    "**/._*",
    "**/#recycle/**",
    "**/#snapshot/**",
    "**/.stversions/**",
    "**/.stfolder/**",
];

/// What a Shelf saves: its type, its locations and exclusion patterns, its rating, tags, and kinds, and the display values.
export interface ShelfValue {
    type: ShelfType;
    scope: ShelfScope;
    filter: ShelfFilter;
    display: DisplayValues;
}

/// What a Shelf lists at one moment: the Scope and the Filter sent to `listEntries`.
export interface ShelfListing {
    scope: EntryScope;
    filter: EntryFilter;
}

/// The current user's Shelves in their order, with the id of the default Shelf while it exists. The daemon creates the default Shelf on the first read.
export interface ShelfList {
    shelves: Shelf[];
    defaultShelfId?: string;
}

export const shelvesQuery = queryOptions({
    queryKey: ["shelves"],
    queryFn: async ({ signal }): Promise<ShelfList> => {
        const list = unwrap(await api.GET("/shelves", { signal }));
        return {
            shelves: list.shelves ?? [],
            ...(list.defaultShelfId === undefined ? {} : { defaultShelfId: list.defaultShelfId }),
        };
    },
});

/// Changes the cached Shelves, keeping the default Shelf's id while a Shelf with it remains.
function updateShelves(client: QueryClient, change: (shelves: Shelf[]) => Shelf[]) {
    client.setQueryData<ShelfList>(shelvesQuery.queryKey, (current) => {
        if (current === undefined) return current;
        const shelves = change(current.shelves);
        const keeps =
            current.defaultShelfId !== undefined && shelves.some((shelf) => shelf.id === current.defaultShelfId);
        return { shelves, ...(keeps ? { defaultShelfId: current.defaultShelfId } : {}) };
    });
}

export type ShelfInput = components["schemas"]["ShelfInput"];

/// The body that creates or replaces a Shelf with this name and value.
export function shelfInput(name: string, value: ShelfValue): ShelfInput {
    return { name: name.trim(), type: value.type, scope: value.scope, filter: value.filter, display: value.display };
}

/// The longest name a Shelf takes, after surrounding whitespace is trimmed.
export const MAX_SHELF_NAME = 100;

/// Creates a Shelf and puts the daemon's answer last in the cached list.
export async function createShelf(client: QueryClient, input: ShelfInput): Promise<Shelf> {
    const shelf = unwrap(await api.POST("/shelves", { body: input }));
    updateShelves(client, (shelves) => [...shelves, shelf]);
    return shelf;
}

/// Replaces a Shelf whole and puts the daemon's answer in its place in the cached list.
export async function replaceShelf(client: QueryClient, id: string, input: ShelfInput): Promise<Shelf> {
    const shelf = unwrap(await api.PUT("/shelves/{shelfId}", { params: { path: { shelfId: id } }, body: input }));
    updateShelves(client, (shelves) => shelves.map((candidate) => (candidate.id === id ? shelf : candidate)));
    return shelf;
}

/// Deletes a Shelf and removes it from the cached list.
export async function deleteShelf(client: QueryClient, id: string): Promise<void> {
    unwrap(await api.DELETE("/shelves/{shelfId}", { params: { path: { shelfId: id } } }));
    updateShelves(client, (shelves) => shelves.filter((candidate) => candidate.id !== id));
}

/// Orders the Shelves as given, which names every Shelf once, and caches the order the daemon returns.
export async function reorderShelves(client: QueryClient, ids: readonly string[]): Promise<Shelf[]> {
    const list = unwrap(await api.PUT("/shelves/order", { body: { ids: [...ids] } }));
    client.setQueryData<ShelfList>(shelvesQuery.queryKey, {
        shelves: list.shelves,
        ...(list.defaultShelfId === undefined ? {} : { defaultShelfId: list.defaultShelfId }),
    });
    return list.shelves;
}

/// The value with `location` added as the last location, or `undefined` when the Shelf already has it.
export function withLocation(value: ShelfValue, location: ShelfLocation): ShelfValue | undefined {
    if (
        value.scope.locations.some(
            (candidate) => candidate.libraryId === location.libraryId && candidate.path === location.path,
        )
    )
        return undefined;
    return { ...value, scope: { ...value.scope, locations: [...value.scope.locations, { ...location }] } };
}

/// The value with `pattern` added as the last exclusion pattern, or `undefined` when the Shelf already has it.
export function withExclude(value: ShelfValue, pattern: string): ShelfValue | undefined {
    const trimmed = pattern.trim();
    const patterns = value.scope.excludePatterns ?? [];
    if (trimmed === "" || patterns.includes(trimmed)) return undefined;
    return { ...value, scope: { ...value.scope, excludePatterns: [...patterns, trimmed] } };
}

/// The kinds a timeline Shelf names: images and videos.
export const TIMELINE_KINDS: readonly EntryKindName[] = ["image", "video"];

/// The value of a new Shelf of `type` over `locations`. A normal Shelf reads only the direct children of its locations, and a timeline Shelf is the default Shelf's:
/// the descendants, the insides of archives, and images and videos.
export function newShelfValue(type: ShelfType, locations: readonly ShelfLocation[]): ShelfValue {
    const scope = {
        locations: locations.map((location) => ({ ...location })),
        excludePatterns: [...DEFAULT_EXCLUDE_PATTERNS],
    };
    if (type === "normal") return { type, scope, filter: {}, display: {} };
    return {
        type,
        scope,
        filter: { kinds: [...TIMELINE_KINDS] },
        display: {},
    };
}

/// The value of a saved Shelf.
export function savedShelfValue(shelf: Shelf): ShelfValue {
    return {
        type: shelf.type,
        scope: { locations: shelf.scope.locations, excludePatterns: shelf.scope.excludePatterns ?? [] },
        filter: shelf.filter,
        display: shelf.display,
    };
}

/// The value with its type changed. A timeline Shelf names only images and videos, so the kinds are narrowed to those chosen among them, or name both when none of them was.
export function withShelfType(value: ShelfValue, type: ShelfType): ShelfValue {
    if (type === value.type) return value;
    if (type === "normal") return { ...value, type };
    const kept = (value.filter.kinds ?? []).filter((kind) => kind === "image" || kind === "video");
    return { ...value, type, filter: { ...value.filter, kinds: kept.length === 0 ? [...TIMELINE_KINDS] : kept } };
}

/// The value with `conditions` as its Scope and Filter, as the conditions panel edits them. Without locations, it starts at the root of every Library in `libraryIds`.
/// The type and the display values are the value's own.
export function withConditions(
    value: ShelfValue,
    conditions: ShelfConditions,
    libraryIds: readonly string[],
): ShelfValue {
    const locations: ShelfLocation[] = conditions.locations
        ? conditions.locations.map((location) => ({ ...location }))
        : libraryIds.map((libraryId) => ({ libraryId, path: "/" }));
    const filter: ShelfFilter = {
        ...(conditions.rating === undefined ? {} : { rating: conditions.rating }),
        ...(conditions.tags.length === 0 ? {} : { tags: [...conditions.tags] }),
        ...(conditions.kinds === undefined ? {} : { kinds: [...conditions.kinds] }),
    };
    const excludePatterns = (conditions.excludePatterns ?? [])
        .map((pattern) => pattern.trim())
        .filter((pattern) => pattern !== "");
    return {
        ...value,
        scope: { locations, excludePatterns },
        filter,
    };
}

/// Whether the Filter has any condition.
export function hasFilterConditions(filter: EntryFilter | ShelfFilter): boolean {
    return (
        ("query" in filter && (filter.query?.trim() ?? "") !== "") ||
        filter.rating !== undefined ||
        (filter.tags?.length ?? 0) > 0 ||
        (filter.kinds?.length ?? 0) > 0
    );
}

/// The Filter that a search's name terms, rating, tags, and kinds make. Whitespace-only terms are none.
export function searchFilter(search: SearchConditions): EntryFilter {
    const query = search.query?.trim() ?? "";
    return {
        ...(query === "" ? {} : { query }),
        ...(search.rating === undefined ? {} : { rating: search.rating }),
        ...(search.tags.length === 0 ? {} : { tags: [...search.tags] }),
        ...(search.kinds === undefined || search.kinds.length === 0 ? {} : { kinds: [...search.kinds] }),
    };
}

/// Whether a search narrows anything: it has a name term, a rating, a tag, or a kind. The two choices of folder view alone do not.
export function isNarrowing(search: SearchConditions | undefined): boolean {
    return search !== undefined && hasFilterConditions(searchFilter(search));
}

/// The number of conditions besides the name terms that narrow a listing, which the narrow screen's sheet button shows.
/// `flat` counts only while the search narrows something, because alone it lists the folder as it is. `archives` is not counted.
export function narrowingConditionCount(search: SearchConditions): number {
    return (
        (search.flat && isNarrowing(search) ? 1 : 0) +
        (search.rating === undefined ? 0 : 1) +
        search.tags.length +
        (search.kinds === undefined ? 0 : 1)
    );
}

/// What the search bar offers over a Shelf: no rating choice when the Shelf has one, and only the Shelf's kinds when it names kinds.
export interface SearchOffer {
    rating: boolean;
    kinds: readonly EntryKindName[];
}

export function searchOffer(filter: EntryFilter | ShelfFilter): SearchOffer {
    const named = filter.kinds ?? [];
    return {
        rating: filter.rating === undefined,
        kinds: named.length === 0 ? ENTRY_KIND_NAMES : ENTRY_KIND_NAMES.filter((kind) => named.includes(kind)),
    };
}

/// The search without what `offer` does not offer, so that a URL cannot widen a Shelf by a rating or a kind the bar would not give.
export function withinOffer(search: SearchConditions, offer: SearchOffer): SearchConditions {
    const { rating, kinds, ...rest } = search;
    const allowed = kinds?.filter((kind) => offer.kinds.includes(kind)) ?? [];
    return {
        ...rest,
        ...(offer.rating && rating !== undefined ? { rating } : {}),
        ...(allowed.length === 0 ? {} : { kinds: allowed }),
    };
}

/// The Shelf's value at a node, with the search joined: the exclusion patterns stay the Shelf's, a normal Shelf's search reads descendants,
/// and a timeline Shelf always reads descendants and the insides of archives. A search that narrows nothing leaves the value as a normal listing.
export function shelfListing(
    value: ShelfValue,
    node: ShelfLocation | undefined,
    search: SearchConditions | undefined,
): ShelfListing {
    const locations = node === undefined ? value.scope.locations : [{ ...node }];
    const searchConditions = search === undefined ? undefined : withinOffer(search, searchOffer(value.filter));
    const narrowing = isNarrowing(searchConditions);
    const insideArchives = value.type === "timeline" || (narrowing && !!searchConditions?.archives);
    const recursive = value.type === "timeline" || narrowing;
    const narrowingFilter = searchConditions === undefined ? {} : searchFilter(searchConditions);
    const terms = narrowingFilter.query?.trim() ?? "";
    const tags = [...new Set([...(value.filter.tags ?? []), ...(narrowingFilter.tags ?? [])])];
    const kinds = narrowingFilter.kinds ?? value.filter.kinds;
    const filter: EntryFilter = {
        ...(terms === "" ? {} : { query: terms }),
        ...(value.filter.rating === undefined
            ? narrowingFilter.rating === undefined
                ? {}
                : { rating: narrowingFilter.rating }
            : { rating: value.filter.rating }),
        ...(tags.length === 0 ? {} : { tags }),
        ...(kinds === undefined || kinds.length === 0 ? {} : { kinds: [...kinds] }),
    };
    return {
        scope: {
            locations: locations.map((location) => ({ ...location })),
            excludePatterns: [...(value.scope.excludePatterns ?? [])],
            recursive,
            insideArchives,
        },
        filter,
    };
}

/// What folder view lists while a search narrows it: the current folder as the only location, with the descendants unless `flat`, the insides of archives
/// when `archives`, and the search's Filter. Its Entries keep their Library-relative paths, so the folder's operations stay.
export interface FolderSearch {
    recursive: boolean;
    insideArchives: boolean;
    filter: EntryFilter;
}

/// The search of folder view as a listing, or `undefined` when it narrows nothing, so that the folder lists as it is.
export function folderSearchOf(search: SearchConditions | undefined): FolderSearch | undefined {
    if (search === undefined || !isNarrowing(search)) return undefined;
    // The insides of archives are looked into only along with the descendants, so `flat` sends none.
    return { recursive: !search.flat, insideArchives: !search.flat && !!search.archives, filter: searchFilter(search) };
}

/// The display values a Shelf's listing uses, resolved value by value from the Shelf and then the display preferences, without folder settings.
export interface ResolvedShelfDisplay {
    layout: Exclude<ShelfLayout, "timeline">;
    tileSize: number;
    thumbnailShape: ThumbnailShape;
    sort: SortPreference;
}

export function resolveShelfDisplay(
    preferences: Preferences,
    display: DisplayValues,
    narrow: boolean,
): ResolvedShelfDisplay {
    const base = narrow ? preferences.narrow : preferences.wide;
    const own = (narrow ? display.narrow : display.wide) ?? {};
    const layout = own.view ?? base.view;
    return {
        // The timeline Layout is a Shelf type's, so a value that names it, such as one saved by an earlier client, lists as a grid.
        layout: layout === "timeline" ? "grid" : layout,
        tileSize: own.tileSize ?? base.tileSize,
        thumbnailShape: own.thumbnailShape ?? base.thumbnailShape,
        sort: display.sort ?? preferences.sort,
    };
}

/// The conditions of a Shelf value, as the conditions panel shows and edits them. The locations are kept as they are, because they were fixed when the Shelf was saved.
export function shelfConditionsOf(value: ShelfValue): ShelfConditions {
    return {
        locations: value.scope.locations.map((location) => ({ ...location })),
        excludePatterns: [...(value.scope.excludePatterns ?? [])],
        ...(value.filter.rating === undefined ? {} : { rating: value.filter.rating }),
        tags: [...(value.filter.tags ?? [])],
        ...(value.filter.kinds === undefined || value.filter.kinds.length === 0
            ? {}
            : { kinds: [...value.filter.kinds] as EntryKindName[] }),
    };
}

/// Whether a Filter's kind names only images, videos, or both, which a timeline Shelf lists.
export function allowsTimeline(filter: EntryFilter): boolean {
    const kinds = filter.kinds ?? [];
    return kinds.length > 0 && kinds.every((kind) => kind === "image" || kind === "video");
}
