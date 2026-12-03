import { joinPath, pathSegments, type ShelfLocation, shelfHref } from "../location";

export interface ShelfCrumb {
    label: string;
    href?: string;
}

/// The breadcrumb of a Shelf: its name, the start that contains the open node, and the path from that start.
export function shelfCrumbs({
    id,
    name,
    locations,
    node,
    libraryNames,
}: {
    id: string;
    name: string;
    locations: readonly ShelfLocation[];
    node: ShelfLocation | undefined;
    libraryNames: ReadonlyMap<string, string>;
}): ShelfCrumb[] {
    if (node === undefined) return [{ label: name }];
    const nodeSegments = pathSegments(node.path);
    const start = locations
        .filter(
            (location) =>
                location.libraryId === node.libraryId &&
                pathSegments(location.path).every((segment, index) => nodeSegments[index] === segment),
        )
        .sort((left, right) => pathSegments(right.path).length - pathSegments(left.path).length)[0] ?? {
        libraryId: node.libraryId,
        path: "/",
    };
    const startSegments = pathSegments(start.path);
    const startLabel =
        start.path === "/"
            ? (libraryNames.get(start.libraryId) ?? start.libraryId)
            : (startSegments.at(-1) ?? libraryNames.get(start.libraryId) ?? start.libraryId);
    const crumbs: ShelfCrumb[] = [
        { label: name, href: shelfHref(id) },
        { label: startLabel, href: shelfHref(id, undefined, undefined, start) },
    ];
    let path = start.path;
    for (const segment of nodeSegments.slice(startSegments.length)) {
        path = joinPath([...pathSegments(path), segment]);
        crumbs.push({ label: segment, href: shelfHref(id, undefined, undefined, { libraryId: node.libraryId, path }) });
    }
    delete crumbs.at(-1)?.href;
    return crumbs;
}
