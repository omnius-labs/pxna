import { useQuery } from "@tanstack/react-query";
import { t } from "i18next";
import { ChevronDown, ChevronRight } from "lucide-react";
import { type MouseEvent, useMemo, useState } from "react";

import { type TimelineSource, timelineMonthsQuery } from "../library/timeline";
import { formatMonth, monthName } from "../library/timelineLayout";

/// What the open Shelf in the timeline Layout gives the list of Shelves for its years and months.
export interface ShelfMonthsProps {
    source: TimelineSource;
    /// The month being viewed (`YYYY-MM`), which is highlighted.
    activeMonth: string | undefined;
    /// Called when a month is pressed, which rereads from that month.
    onSelectMonth: (month: string) => void;
    /// The URL a month links to, for opening it in another tab.
    monthHref: (month: string) => string;
}

/// The rows have the tree's height, and the column of the open mark sits where the tree puts it.
const ROW =
    "flex h-8 items-center gap-1 pr-3 outline-none max-md:h-11 focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-ring";

/// The years and months of a Shelf in the timeline Layout, newest first with their counts, in the shape of the tree one level below the Shelf.
/// A year opens and closes; at first only the year of the month being viewed, or the newest year when there is none, is open, and the year the month being viewed moves into opens too.
export function ShelfMonths({ source, activeMonth, onSelectMonth, monthHref }: ShelfMonthsProps) {
    const months = useQuery(timelineMonthsQuery(source));
    const years = useMemo(() => {
        const byYear = new Map<string, { month: string; count: number }[]>();
        for (const item of months.data ?? []) {
            const year = item.month.slice(0, 4);
            byYear.set(year, [...(byYear.get(year) ?? []), item]);
        }
        return [...byYear].map(([year, items]) => ({
            year,
            items,
            count: items.reduce((sum, item) => sum + item.count, 0),
        }));
    }, [months.data]);
    const autoYear = activeMonth?.slice(0, 4) ?? years[0]?.year;
    // The open years and the year last opened by itself. A year opens by itself only when that year changes, so closing the year being viewed keeps it closed.
    const [expanded, setExpanded] = useState<{ years: ReadonlySet<string>; auto: string | undefined }>({
        years: new Set(),
        auto: undefined,
    });
    if (autoYear !== undefined && autoYear !== expanded.auto) {
        setExpanded({ years: new Set([...expanded.years, autoYear]), auto: autoYear });
    }
    const toggleYear = (year: string) =>
        setExpanded((current) => {
            const next = new Set(current.years);
            if (!next.delete(year)) next.add(year);
            return { ...current, years: next };
        });
    const select = (event: MouseEvent<HTMLAnchorElement>, month: string) => {
        if (event.button !== 0 || event.metaKey || event.ctrlKey || event.shiftKey || event.altKey) return;
        event.preventDefault();
        onSelectMonth(month);
    };

    if (months.isError) return <p className="py-1 pl-9 text-muted-foreground">{t("timelineSidebar.monthsFailed")}</p>;
    if (months.data === undefined) return <p className="py-1 pl-9 text-muted-foreground">{t("common.loading")}</p>;
    if (years.length === 0) return <p className="py-1 pl-9 text-muted-foreground">{t("timelineSidebar.empty")}</p>;
    return (
        <ul aria-label={t("timelineSidebar.yearsAndMonths")}>
            {years.map(({ year, items, count }) => {
                const open = expanded.years.has(year);
                return (
                    <li key={year}>
                        <button
                            type="button"
                            aria-expanded={open}
                            onClick={() => toggleYear(year)}
                            className={`${ROW} w-full pl-5 text-left hover:bg-sidebar-accent`}
                        >
                            <span aria-hidden="true" className="flex w-4 shrink-0 justify-center text-muted-foreground">
                                {open ? <ChevronDown className="size-3.5" /> : <ChevronRight className="size-3.5" />}
                            </span>
                            <span className="min-w-0 flex-1 truncate">{t("timelineSidebar.year", { year })}</span>
                            <span className="tabular-nums text-muted-foreground">{count}</span>
                        </button>
                        {open && (
                            <ul>
                                {items.map((item) => {
                                    const current = item.month === activeMonth;
                                    return (
                                        <li key={item.month}>
                                            <a
                                                href={monthHref(item.month)}
                                                aria-current={current ? "true" : undefined}
                                                title={formatMonth(item.month)}
                                                onClick={(event) => select(event, item.month)}
                                                className={`${ROW} pl-[2.125rem] ${current ? "bg-sidebar-accent font-medium text-sidebar-accent-foreground" : "hover:bg-sidebar-accent"}`}
                                            >
                                                <span aria-hidden="true" className="inline-block w-4 shrink-0" />
                                                <span className="min-w-0 flex-1 truncate">
                                                    {t("timelineSidebar.month", {
                                                        month: monthName(Number(item.month.slice(5))),
                                                    })}
                                                </span>
                                                <span className="tabular-nums text-muted-foreground">{item.count}</span>
                                            </a>
                                        </li>
                                    );
                                })}
                            </ul>
                        )}
                    </li>
                );
            })}
        </ul>
    );
}
