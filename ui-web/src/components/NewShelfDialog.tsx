import { useQuery, useQueryClient } from "@tanstack/react-query";
import { useNavigate } from "@tanstack/react-router";
import { t } from "i18next";
import { requestPanelUnfold } from "../library/conditionsPanel";
import { toastError } from "../library/notify";
import { librariesQuery } from "../library/queries";
import { createShelf, newShelfValue, shelfInput } from "../library/shelves";
import { type ShelfLocation, shelfHref } from "../location";
import { ShelfNameDialog } from "./ShelfNameDialog";

/// The dialog that creates a Shelf by a name and a Shelf type and opens it with the conditions panel unfolded.
/// With `location`, that folder or archive is the only location; without it, the locations are the roots of every Library.
export function NewShelfDialog({ location, onClose }: { location?: ShelfLocation; onClose(): void }) {
    const client = useQueryClient();
    const navigate = useNavigate();
    const libraries = useQuery(librariesQuery);
    return (
        <ShelfNameDialog
            title={t("shelf.nameTitle")}
            submitLabel={t("shelf.createSubmit")}
            chooseType
            onClose={onClose}
            onSubmit={async (name, type) => {
                const locations =
                    location === undefined
                        ? (libraries.data ?? []).map((library) => ({ libraryId: library.id, path: "/" }))
                        : [location];
                try {
                    const shelf = await createShelf(client, shelfInput(name, newShelfValue(type, locations)));
                    requestPanelUnfold(shelf.id);
                    void navigate({ href: shelfHref(shelf.id) });
                } catch (error) {
                    toastError(t("shelf.createFailed"));
                    throw error;
                }
            }}
        />
    );
}
