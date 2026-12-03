import { useQueries, useQuery } from "@tanstack/react-query";
import { useMemo } from "react";

import { entryKind } from "../library/entries";
import { entryQuery, librariesQuery } from "../library/queries";
import type { TreeLibrary } from "../library/tree";
import { pathSegments, type ShelfStart } from "../location";
import { Tree } from "./Tree";

/// What the open normal Shelf gives the list of Shelves for the tree under its row.
export interface ShelfNodesProps {
    /// The starts of the Shelf as it is now, which are the roots of the tree.
    starts: readonly ShelfStart[];
    /// The excluded places of the Shelf as it is now, which are not in the tree.
    excludes: readonly ShelfStart[];
    /// The node open in the listing, which is highlighted. Absent when the Shelf's row lists every start.
    node: ShelfStart | undefined;
    /// Called when a folder or an archive of the tree is pressed, which lists from it with the Shelf's conditions.
    onSelect: (node: ShelfStart) => void;
    /// Adds a folder or an archive to the Shelf's excluded places, from the context menu of a node.
    ignore?: (place: ShelfStart) => void;
}

/// Whether the place at `path` of `library` is `ancestor`, or under it, as segments of the same Library.
function isAtOrUnder(place: ShelfStart, ancestor: ShelfStart): boolean {
    if (place.libraryId !== ancestor.libraryId) return false;
    const ancestorSegments = pathSegments(ancestor.path);
    return pathSegments(place.path).slice(0, ancestorSegments.length).join("/") === ancestorSegments.join("/");
}

/// The folders and archives under a normal Shelf's row: its starts, each shown by its Library name and Library-relative path, which open to the folders and archives under them as the Library tree does.
/// An excluded place and what is under it are not in it, and a start under another start of the same Library is shown only under that one.
export function ShelfTree({ starts, excludes, node, onSelect, ignore }: ShelfNodesProps) {
    const libraries = useQuery(librariesQuery);
    const names = useMemo(
        () => new Map((libraries.data ?? []).map((library) => [library.id, library.name])),
        [libraries.data],
    );
    const readonlyLibraries = useMemo(
        () => new Set((libraries.data ?? []).filter((library) => library.readonly).map((library) => library.id)),
        [libraries.data],
    );
    const startsKey = JSON.stringify(starts);
    const excludesKey = JSON.stringify(excludes);
    const shown = useMemo(
        () =>
            starts.filter(
                (start, index) =>
                    !excludes.some((place) => isAtOrUnder(start, place)) &&
                    !starts.some(
                        (other, otherIndex) =>
                            otherIndex !== index &&
                            isAtOrUnder(start, other) &&
                            (!isAtOrUnder(other, start) || otherIndex < index),
                    ),
            ),
        [startsKey, excludesKey],
    );
    // A start below a Library's root is read as the Library lists it, which tells a folder from an archive and says whether it is read-only itself.
    const faces = useQueries({
        queries: shown.map((start) => ({ ...entryQuery(start.libraryId, start.path), enabled: start.path !== "/" })),
    });
    const facesKey = faces
        .map((face) => (face.data ? `${face.data.kind}:${face.data.metadata?.readonly}` : "-"))
        .join(",");
    const roots = useMemo<TreeLibrary[]>(
        () =>
            shown.map((start, index) => {
                const face = faces[index]?.data;
                return {
                    id: start.libraryId,
                    name: `${names.get(start.libraryId) ?? start.libraryId}${start.path === "/" ? "" : start.path}`,
                    path: start.path,
                    readonly: readonlyLibraries.has(start.libraryId),
                    ...(face === undefined
                        ? {}
                        : { kind: entryKind(face), ownReadonly: face.metadata?.readonly !== false }),
                };
            }),
        [shown, facesKey, names, readonlyLibraries],
    );
    const excluded = useMemo(
        () => (libraryId: string, path: string) => excludes.some((place) => isAtOrUnder({ libraryId, path }, place)),
        [excludesKey],
    );
    return (
        <div className="h-72 overflow-hidden border-y bg-sidebar">
            <Tree
                roots={roots}
                excluded={excluded}
                location={node}
                onSelect={(selected) => onSelect({ libraryId: selected.libraryId, path: selected.path })}
                {...(ignore === undefined ? {} : { ignore })}
            />
        </div>
    );
}
