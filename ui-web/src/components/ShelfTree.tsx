import { useQueries, useQuery } from "@tanstack/react-query";
import { useMemo } from "react";
import { entryKind } from "../library/entries";
import { compileExcludePatterns } from "../library/excludePatterns";
import { entryQuery, librariesQuery } from "../library/queries";
import type { TreeLibrary } from "../library/tree";
import { pathSegments, type ShelfLocation } from "../location";
import { Tree } from "./Tree";

/// What the open normal Shelf gives the list of Shelves for the tree under its row.
export interface ShelfNodesProps {
    /// The locations of the Shelf as it is now, which are the roots of the tree.
    locations: readonly ShelfLocation[];
    /// The exclusion patterns of the Shelf as it is now, which are not in the tree.
    excludePatterns: readonly string[];
    /// The node open in the listing, which is highlighted. Absent when the Shelf's row lists every location.
    node: ShelfLocation | undefined;
    /// Called when a folder or an archive of the tree is pressed, which lists from it with the Shelf's conditions.
    onSelect: (node: ShelfLocation) => void;
    /// Whether the tree is under an open Shelf. A tree under a Shelf that is not open only looks and moves.
    interactive?: boolean;
}

/// Whether the place at `path` of `library` is `ancestor`, or under it, as segments of the same Library.
function isAtOrUnder(place: ShelfLocation, ancestor: ShelfLocation): boolean {
    if (place.libraryId !== ancestor.libraryId) return false;
    const ancestorSegments = pathSegments(ancestor.path);
    return pathSegments(place.path).slice(0, ancestorSegments.length).join("/") === ancestorSegments.join("/");
}

/// The folders and archives under a normal Shelf's row: its locations, each shown by its Library name and Library-relative path, which open to the folders and archives under them as the Library tree does.
/// An excluded place and what is under it are not in it, and a location under another location of the same Library is shown only under that one.
export function ShelfTree({ locations, excludePatterns, node, onSelect, interactive = true }: ShelfNodesProps) {
    const libraries = useQuery(librariesQuery);
    const names = useMemo(
        () => new Map((libraries.data ?? []).map((library) => [library.id, library.name])),
        [libraries.data],
    );
    const readonlyLibraries = useMemo(
        () => new Set((libraries.data ?? []).filter((library) => library.readonly).map((library) => library.id)),
        [libraries.data],
    );
    const locationsKey = JSON.stringify(locations);
    const patternsKey = JSON.stringify(excludePatterns);
    const librariesKey = JSON.stringify(libraries.data?.map((library) => [library.id, library.name]) ?? []);
    const excluded = useMemo(
        () => compileExcludePatterns(excludePatterns, libraries.data ?? []),
        [patternsKey, librariesKey],
    );
    const shown = useMemo(
        () =>
            locations.filter(
                (location, index) =>
                    !excluded.isExcluded(location.libraryId, location.path) &&
                    !locations.some(
                        (other, otherIndex) =>
                            otherIndex !== index &&
                            isAtOrUnder(location, other) &&
                            (!isAtOrUnder(other, location) || otherIndex < index),
                    ),
            ),
        [locationsKey, patternsKey, excluded],
    );
    // A location below a Library's root is read as the Library lists it, which tells a folder from an archive and says whether it is read-only itself.
    const faces = useQueries({
        queries: shown.map((location) => ({
            ...entryQuery(location.libraryId, location.path),
            enabled: location.path !== "/",
        })),
    });
    const facesKey = faces
        .map((face) => (face.data ? `${face.data.kind}:${face.data.metadata?.readonly}` : "-"))
        .join(",");
    const roots = useMemo<TreeLibrary[]>(
        () =>
            shown.map((location, index) => {
                const face = faces[index]?.data;
                return {
                    id: location.libraryId,
                    name: `${names.get(location.libraryId) ?? location.libraryId}${location.path === "/" ? "" : location.path}`,
                    path: location.path,
                    readonly: readonlyLibraries.has(location.libraryId),
                    ...(face === undefined
                        ? {}
                        : { kind: entryKind(face), ownReadonly: face.metadata?.readonly !== false }),
                };
            }),
        [shown, facesKey, names, readonlyLibraries],
    );
    return (
        <div className="h-72 overflow-hidden border-y bg-sidebar">
            <Tree
                roots={roots}
                excluded={(libraryId, path) => excluded.isExcluded(libraryId, path)}
                location={node}
                onSelect={(selected) => onSelect({ libraryId: selected.libraryId, path: selected.path })}
                readOnly={!interactive}
            />
        </div>
    );
}
