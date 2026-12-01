import { useQuery, useQueryClient } from "@tanstack/react-query";
import { useNavigate } from "@tanstack/react-router";
import { t } from "i18next";
import { toast } from "sonner";

import { requestPanelUnfold } from "../library/conditionsPanel";
import { librariesQuery } from "../library/queries";
import { createShelf, newShelfValue, shelfInput } from "../library/shelves";
import { type ShelfStart, shelfHref } from "../location";
import { ShelfNameDialog } from "./ShelfNameDialog";

/// The dialog that creates a Shelf by a name and a Shelf type and opens it with the conditions panel unfolded.
/// With `start`, that folder or archive is the only start; without it, the starts are the roots of every Library.
export function NewShelfDialog({ start, onClose }: { start?: ShelfStart; onClose(): void }) {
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
                const starts =
                    start === undefined
                        ? (libraries.data ?? []).map((library) => ({ libraryId: library.id, path: "/" }))
                        : [start];
                try {
                    const shelf = await createShelf(client, shelfInput(name, newShelfValue(type, starts)));
                    requestPanelUnfold(shelf.id);
                    void navigate({ href: shelfHref(shelf.id) });
                } catch (error) {
                    toast.error(t("shelf.createFailed"));
                    throw error;
                }
            }}
        />
    );
}
