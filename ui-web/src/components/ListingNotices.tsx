import { useQuery } from "@tanstack/react-query";
import { t } from "i18next";

import { librariesQuery } from "../library/queries";
import type { ShelfStart } from "../location";

interface ListingNoticesProps {
    /// The result is cut off, so part of it is not shown.
    truncated: boolean;
    /// The listing is one the name index answers, but the server walked, so the result may be incomplete.
    indexing: boolean;
    /// The starts of a Shelf that name nothing.
    missing?: readonly ShelfStart[];
}

/// The notices above a listing's results.
export function ListingNotices({ truncated, indexing, missing = [] }: ListingNoticesProps) {
    // The names are read only to list missing starts.
    const libraries = useQuery({ ...librariesQuery, enabled: missing.length > 0 });
    const names = new Map((libraries.data ?? []).map((library) => [library.id, library.name]));
    return (
        <>
            {indexing && (
                <p role="status" className="shrink-0 border-b p-3 text-sm text-muted-foreground">
                    {t("common.indexBuilding")}
                </p>
            )}
            {truncated && (
                <p role="status" className="shrink-0 border-b p-3 text-sm text-muted-foreground">
                    {t("common.partialResults")}
                </p>
            )}
            {missing.length > 0 && (
                <div role="status" className="shrink-0 border-b p-3 text-sm text-muted-foreground">
                    <p>{t("shelf.missingStarts")}</p>
                    <ul className="list-inside list-disc">
                        {missing.map((start) => {
                            const label = `${names.get(start.libraryId) ?? start.libraryId}${start.path === "/" ? "" : start.path}`;
                            return <li key={`${start.libraryId}:${start.path}`}>{label}</li>;
                        })}
                    </ul>
                </div>
            )}
        </>
    );
}
