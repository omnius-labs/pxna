import { t } from "i18next";
import { ChevronDown, SlidersHorizontal, X } from "lucide-react";
import { type ReactNode, useEffect, useRef, useState } from "react";

import { ENTRY_KIND_LABELS } from "../library/entries";
import { narrowingConditionCount, type SearchOffer } from "../library/shelves";
import { ENTRY_KIND_NAMES, type SearchConditions, type SearchPlace } from "../location";
import { CheckField, KindsField, RatingField, TagsField, TermsField } from "./ShelfConditionsPanel";
import { Button } from "./ui/button";
import { Input } from "./ui/input";
import { Popover, PopoverContent, PopoverTrigger } from "./ui/popover";
import { Sheet, SheetContent, SheetDescription, SheetHeader, SheetTitle } from "./ui/sheet";

interface SearchBarProps {
    /// The conditions in the URL, or none while the bar is open with nothing entered.
    search: SearchConditions | undefined;
    /// Called with the changed conditions. The name terms are called only after input stops for 300 ms.
    onChange: (next: SearchConditions) => void;
    /// Closes the bar and clears the search.
    onClose: () => void;
    /// Where the bar searches: folder view offers the two Scope choices, a normal Shelf only the archive choice, and a timeline Shelf neither.
    place: SearchPlace;
    /// What a Shelf's Filter leaves to the bar. Folder view offers everything.
    offer?: SearchOffer | undefined;
    /// Changes whenever the field for name terms is to be focused, which the search button and `/` ask for, and the bar's first drawing does too.
    focusRequest: number;
    narrow: boolean;
}

const NO_SEARCH: SearchConditions = { tags: [] };

/// The first two values and how many more there are, so that a button stays short however many values are chosen.
function summary(values: readonly string[]): string {
    return values.length > 2 ? `${values.slice(0, 2).join(", ")} +${values.length - 2}` : values.join(", ");
}

/// A button of the wide bar that names a condition and shows its value, and opens the condition's choices in a popover.
/// A condition that narrows or widens the listing fills the button, so what is in effect shows without opening it.
function ConditionButton({
    label,
    value,
    active,
    children,
}: {
    label: string;
    value: string;
    active: boolean;
    children: ReactNode;
}) {
    return (
        <Popover>
            <PopoverTrigger asChild>
                <Button
                    variant={active ? "default" : "outline"}
                    size="sm"
                    className="h-8 max-w-64 shrink-0 gap-1.5"
                    title={`${label}: ${value}`}
                >
                    <span className={active ? "opacity-70" : "text-muted-foreground"}>{label}</span>{" "}
                    <span className="truncate">{value}</span>
                    <ChevronDown />
                </Button>
            </PopoverTrigger>
            <PopoverContent align="start" className="w-auto max-w-72 min-w-48 gap-2">
                {children}
            </PopoverContent>
        </Popover>
    );
}

/// The button at the end of a popover that removes its condition, shown while the condition is in effect.
function ClearButton({ onClick }: { onClick: () => void }) {
    return (
        <div className="border-t pt-1">
            <Button
                variant="ghost"
                size="sm"
                className="h-7 w-full justify-start px-2 text-xs text-muted-foreground"
                onClick={onClick}
            >
                {t("search.clear")}
            </Button>
        </div>
    );
}

/// The tag words in a popover, with a field that shows only the words containing what is typed.
function TagsMenu({
    conditions,
    onChange,
}: {
    conditions: SearchConditions;
    onChange: (next: SearchConditions) => void;
}) {
    const [match, setMatch] = useState("");
    return (
        <>
            <Input
                type="search"
                aria-label={t("search.filterTags")}
                placeholder={t("search.filterTags")}
                className="h-7"
                value={match}
                onChange={(event) => setMatch(event.target.value)}
            />
            {/* `relative` keeps the field's `sr-only` legend inside this scrolled list. */}
            <div className="relative max-h-64 overflow-y-auto">
                <TagsField conditions={conditions} onChange={onChange} idPrefix="search" bare match={match} />
            </div>
            {conditions.tags.length > 0 && <ClearButton onClick={() => onChange({ ...conditions, tags: [] })} />}
        </>
    );
}

/// The search bar above the listing of folder view or of a Shelf: the field for name terms, the rating, the tag words, the kinds, and, in folder view, the two choices of the Scope.
/// On a wide screen the conditions other than the name terms are buttons that show their values and open their choices in popovers,
/// so the bar keeps one line until the listing is too narrow, and then wraps a whole button at a time.
/// On a narrow screen the row below the header holds the field, and the other conditions are in a sheet whose button shows their number.
export function SearchBar({ search, onChange, onClose, place, offer, focusRequest, narrow }: SearchBarProps) {
    const conditions = search ?? NO_SEARCH;
    const input = useRef<HTMLInputElement>(null);
    // The effect depends on the request, not on the field, so it focuses once for each request.
    // biome-ignore lint/correctness/useExhaustiveDependencies: the counter is the trigger
    useEffect(() => {
        input.current?.focus();
    }, [focusRequest]);
    const [sheet, setSheet] = useState(false);
    const count = narrowingConditionCount(conditions);
    const field = (
        <TermsField
            value={conditions.query}
            onChange={(query) => onChange({ ...conditions, query })}
            input={input}
            label={t("search.query")}
        />
    );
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
    // The choice stays in the URL for when it applies again, but in folder view it has no effect while subfolders are left out.
    // A timeline Shelf always reads the insides of archives.
    const archives = place === "folder" ? !conditions.flat && !!conditions.archives : !!conditions.archives;
    const scopeChoices = (
        <>
            {place === "folder" && (
                <CheckField
                    id="search-flat"
                    label={t("search.flat")}
                    checked={!!conditions.flat}
                    onCheckedChange={(checked) => onChange({ ...conditions, flat: checked || undefined })}
                />
            )}
            {place !== "timelineShelf" && (
                <CheckField
                    id="search-archives"
                    label={t("shelf.insideArchives")}
                    checked={archives}
                    disabled={place === "folder" && !!conditions.flat}
                    onCheckedChange={(checked) => onChange({ ...conditions, archives: checked || undefined })}
                />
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
                        <div className="flex flex-col gap-3 px-4 pb-4">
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
                            {scopeChoices}
                        </div>
                    </SheetContent>
                </Sheet>
            </section>
        );
    }
    const kinds = conditions.kinds?.filter((kind) => offer?.kinds.includes(kind) ?? true) ?? [];
    const scope =
        place === "folder" && conditions.flat ? t("search.flat") : archives ? t("shelf.insideArchives") : undefined;
    return (
        <section aria-label={t("search.bar")} className="flex shrink-0 items-start gap-2 border-b px-3 py-2">
            {/* The field and the buttons wrap a whole button at a time, and the close button stays at the top right. */}
            <div className="flex min-w-0 flex-1 flex-wrap items-center gap-2">
                <div className="max-w-80 min-w-40 flex-[1_1_14rem]">{field}</div>
                {offer?.rating !== false && (
                    <ConditionButton
                        label={t("common.rating")}
                        value={conditions.rating === undefined ? t("shelf.all") : t(`rating.${conditions.rating}`)}
                        active={conditions.rating !== undefined}
                    >
                        <RatingField conditions={conditions} onChange={onChange} name="search-rating" bare />
                    </ConditionButton>
                )}
                <ConditionButton
                    label={t("common.tags")}
                    value={conditions.tags.length === 0 ? t("search.any") : summary(conditions.tags)}
                    active={conditions.tags.length > 0}
                >
                    <TagsMenu conditions={conditions} onChange={onChange} />
                </ConditionButton>
                <ConditionButton
                    label={t("shelf.kinds")}
                    value={
                        kinds.length === 0
                            ? t("shelf.all")
                            : summary(
                                  ENTRY_KIND_NAMES.filter((kind) => kinds.includes(kind)).map(
                                      (kind) => ENTRY_KIND_LABELS[kind],
                                  ),
                              )
                    }
                    active={kinds.length > 0}
                >
                    <KindsField
                        conditions={conditions}
                        onChange={onChange}
                        idPrefix="search"
                        bare
                        {...(offer === undefined ? {} : { offered: offer.kinds })}
                    />
                    {conditions.kinds !== undefined && (
                        <ClearButton onClick={() => onChange({ ...conditions, kinds: undefined })} />
                    )}
                </ConditionButton>
                {place !== "timelineShelf" && (
                    <ConditionButton
                        label={t("search.scope")}
                        value={scope ?? t("search.scopeDefault")}
                        active={scope !== undefined}
                    >
                        <div className="flex flex-col gap-1.5">{scopeChoices}</div>
                    </ConditionButton>
                )}
            </div>
            {close}
        </section>
    );
}
