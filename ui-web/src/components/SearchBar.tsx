import { t } from "i18next";
import { SlidersHorizontal, X } from "lucide-react";
import { useEffect, useRef, useState } from "react";

import { narrowingConditionCount, type SearchOffer } from "../library/shelves";
import type { SearchConditions } from "../location";
import { CheckField, KindsField, RatingField, TagsField, TermsField } from "./ShelfConditionsPanel";
import { Button } from "./ui/button";
import { Sheet, SheetContent, SheetDescription, SheetHeader, SheetTitle } from "./ui/sheet";

interface SearchBarProps {
    /// The conditions in the URL, or none while the bar is open with nothing entered.
    search: SearchConditions | undefined;
    /// Called with the changed conditions. The name terms are called only after input stops for 300 ms.
    onChange: (next: SearchConditions) => void;
    /// Closes the bar and clears the search.
    onClose: () => void;
    /// Folder view, which also offers "サブフォルダを含めない" and "アーカイブの中も探す". A Shelf's Scope stays the Shelf's.
    folder: boolean;
    /// What a Shelf's Filter leaves to the bar. Folder view offers everything.
    offer?: SearchOffer | undefined;
    /// Changes whenever the field for name terms is to be focused, which the search button and `/` ask for, and the bar's first drawing does too.
    focusRequest: number;
    narrow: boolean;
}

const NO_SEARCH: SearchConditions = { tags: [] };

/// The search bar above the listing of folder view or of a Shelf: the field for name terms, the rating, the tag words, the kinds, and, in folder view, the two choices of the Scope.
/// On a narrow screen the row below the header holds the field, and the other conditions are in a sheet whose button shows their number.
export function SearchBar({ search, onChange, onClose, folder, offer, focusRequest, narrow }: SearchBarProps) {
    const conditions = search ?? NO_SEARCH;
    const input = useRef<HTMLInputElement>(null);
    // The effect depends on the request, not on the field, so it focuses once for each request.
    // biome-ignore lint/correctness/useExhaustiveDependencies: the counter is the trigger
    useEffect(() => {
        input.current?.focus();
    }, [focusRequest]);
    const [sheet, setSheet] = useState(false);
    const count = narrowingConditionCount(conditions);
    const field = <TermsField conditions={conditions} onChange={onChange} input={input} label={t("search.query")} />;
    const close = (
        <Button
            variant="ghost"
            size="icon"
            className="size-8 shrink-0"
            aria-label={t("search.close")}
            onClick={onClose}
        >
            <X />
        </Button>
    );
    const others = (
        <>
            {offer?.rating !== false && (
                <RatingField conditions={conditions} onChange={onChange} name="search-rating" />
            )}
            <TagsField conditions={conditions} onChange={onChange} idPrefix="search" />
            <KindsField
                conditions={conditions}
                onChange={onChange}
                idPrefix="search"
                {...(offer === undefined ? {} : { offered: offer.kinds })}
            />
            {folder && (
                <>
                    <CheckField
                        id="search-flat"
                        label={t("search.flat")}
                        checked={!!conditions.flat}
                        onCheckedChange={(checked) => onChange({ ...conditions, flat: checked || undefined })}
                    />
                    <CheckField
                        id="search-archives"
                        label={t("shelf.insideArchives")}
                        // The insides of archives are looked into only along with the subfolders. The choice stays in the URL for when they are included again.
                        checked={!conditions.flat && !!conditions.archives}
                        disabled={!!conditions.flat}
                        onCheckedChange={(checked) => onChange({ ...conditions, archives: checked || undefined })}
                    />
                </>
            )}
        </>
    );

    if (narrow) {
        return (
            <section aria-label={t("search.bar")} className="flex shrink-0 items-center gap-1 border-b px-2 py-1.5">
                <div className="min-w-0 flex-1">{field}</div>
                <Button
                    variant="outline"
                    size="sm"
                    className="h-8 shrink-0 gap-1"
                    aria-label={t("search.conditionsCount", { n: count })}
                    onClick={() => setSheet(true)}
                >
                    <SlidersHorizontal />
                    {count > 0 && <span>{count}</span>}
                </Button>
                {close}
                <Sheet open={sheet} onOpenChange={setSheet}>
                    <SheetContent side="bottom" className="max-h-[80dvh] overflow-y-auto">
                        <SheetHeader>
                            <SheetTitle>{t("search.conditionsTitle")}</SheetTitle>
                            <SheetDescription className="sr-only">{t("search.conditionsDescription")}</SheetDescription>
                        </SheetHeader>
                        <div className="flex flex-col gap-3 px-4 pb-4">{others}</div>
                    </SheetContent>
                </Sheet>
            </section>
        );
    }
    return (
        <section
            aria-label={t("search.bar")}
            className="flex shrink-0 flex-wrap items-center gap-x-4 gap-y-2 border-b px-3 py-2"
        >
            <div className="w-56 shrink-0">{field}</div>
            {others}
            <div className="ml-auto">{close}</div>
        </section>
    );
}
