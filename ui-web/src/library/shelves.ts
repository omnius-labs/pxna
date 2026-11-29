import { type QueryClient, queryOptions } from "@tanstack/react-query";

import { api, unwrap } from "../api/client";
import type { components } from "../api/schema";
import type { EntryKindName, ShelfLayout, ShelfStart, UnsavedShelfLocation } from "../location";
import type { Preferences, SortPreference } from "./preferences";

export type Shelf = components["schemas"]["Shelf"];
export type EntryScope = components["schemas"]["EntryScope"];
export type EntryFilter = components["schemas"]["EntryFilter"];
export type DisplayValues = components["schemas"]["DisplayValues"];
type ThumbnailShape = components["schemas"]["ThumbnailShape"];

/// What a Shelf lists and how, saved or unsaved: the Scope and the Filter sent to `listEntries` as they are, and the display values.
export interface ShelfValue {
    scope: EntryScope;
    filter: EntryFilter;
    display: DisplayValues;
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
    return { name: name.trim(), scope: value.scope, filter: value.filter, display: value.display };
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

/// The value with `start` added as the last start, or `undefined` when the Shelf already has it.
export function withStart(value: ShelfValue, start: ShelfStart): ShelfValue | undefined {
    if (
        value.scope.starts.some((candidate) => candidate.libraryId === start.libraryId && candidate.path === start.path)
    )
        return undefined;
    return { ...value, scope: { ...value.scope, starts: [...value.scope.starts, { ...start }] } };
}

/// The value of a Shelf whose only start is `start`, reading its descendants, with no Filter or display values.
export function startShelfValue(start: ShelfStart): ShelfValue {
    return { scope: { starts: [{ ...start }], recursive: true }, filter: {}, display: {} };
}

/// The value of a saved Shelf.
export function savedShelfValue(shelf: Shelf): ShelfValue {
    return { scope: shelf.scope, filter: shelf.filter, display: shelf.display };
}

/// The value of an Unsaved Shelf. Without starts, it starts at the root of every Library in `libraryIds`.
export function unsavedShelfValue(location: UnsavedShelfLocation, libraryIds: readonly string[]): ShelfValue {
    const starts: ShelfStart[] = location.starts
        ? location.starts.map((start) => ({ ...start }))
        : libraryIds.map((libraryId) => ({ libraryId, path: "/" }));
    const query = location.query?.trim() ?? "";
    const filter: EntryFilter = {
        ...(query === "" ? {} : { query }),
        ...(location.rating === undefined ? {} : { rating: location.rating }),
        ...(location.tags.length === 0 ? {} : { tags: [...location.tags] }),
        ...(location.kinds === undefined ? {} : { kinds: [...location.kinds] }),
    };
    const layout = location.layout;
    return {
        scope: { starts, recursive: !location.flat, insideArchives: !!location.archives },
        filter,
        display: layout === undefined ? {} : { wide: { view: layout }, narrow: { view: layout } },
    };
}

/// Whether the Filter has any condition. An Unsaved Shelf whose only condition is its starts is not requested.
export function hasFilterConditions(filter: EntryFilter): boolean {
    return (
        (filter.query?.trim() ?? "") !== "" ||
        filter.rating !== undefined ||
        (filter.tags?.length ?? 0) > 0 ||
        (filter.kinds?.length ?? 0) > 0
    );
}

/// The number of conditions besides the name terms that narrow the listing, which the narrow screen's conditions button shows.
export function narrowingConditionCount(location: UnsavedShelfLocation): number {
    return (
        (location.starts === undefined ? 0 : 1) +
        (location.flat ? 1 : 0) +
        (location.rating === undefined ? 0 : 1) +
        location.tags.length +
        (location.kinds === undefined ? 0 : 1)
    );
}

/// The display values a Shelf's listing uses, resolved value by value from the Shelf and then the display preferences, without folder settings.
export interface ResolvedShelfDisplay {
    layout: ShelfLayout;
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
    return {
        layout: own.view ?? base.view,
        tileSize: own.tileSize ?? base.tileSize,
        thumbnailShape: own.thumbnailShape ?? base.thumbnailShape,
        sort: display.sort ?? preferences.sort,
    };
}

/// The location of a Shelf value, for writing a changed condition back into an Unsaved Shelf's URL.
/// Starts at the root of every Library in `libraryIds` are written as no starts, so Libraries added later are listed too.
/// A saved Shelf, which passes no `libraryIds`, keeps its starts as they are, because its starts were fixed when it was saved.
export function unsavedShelfLocationOf(
    value: ShelfValue,
    libraryIds: readonly string[] | undefined,
    layout: ShelfLayout | undefined,
): UnsavedShelfLocation {
    const starts = value.scope.starts;
    const everyRoot =
        libraryIds !== undefined &&
        starts.length === libraryIds.length &&
        starts.every((start, index) => start.path === "/" && start.libraryId === libraryIds[index]);
    const query = value.filter.query?.trim();
    return {
        ...(everyRoot ? {} : { starts: starts.map((start) => ({ ...start })) }),
        ...(value.scope.recursive === false ? { flat: true } : {}),
        ...(value.scope.insideArchives ? { archives: true } : {}),
        ...(query ? { query } : {}),
        ...(value.filter.rating === undefined ? {} : { rating: value.filter.rating }),
        tags: [...(value.filter.tags ?? [])],
        ...(value.filter.kinds === undefined || value.filter.kinds.length === 0
            ? {}
            : { kinds: [...value.filter.kinds] as EntryKindName[] }),
        ...(layout === undefined ? {} : { layout }),
    };
}

/// Whether a Filter's kind names only images, videos, or both, which the timeline Layout lists.
export function allowsTimeline(filter: EntryFilter): boolean {
    const kinds = filter.kinds ?? [];
    return kinds.length > 0 && kinds.every((kind) => kind === "image" || kind === "video");
}
