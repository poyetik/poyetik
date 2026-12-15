import { failure } from "./failure.ts";
import { blockLabel, cardBlocks, COLUMNS, currentStepIndex, parseBoardBytes, withStatus, type Board, type Card, type ColumnId, type StepWithStatus } from "./board.ts";

/** A step prepared for display, with its 1-based number in the card, which a block's list cannot count alone. */
export interface NumberedStep extends StepWithStatus {
  /** The step's number in its card, as the CLI's `step` commands take it. */
  readonly number: number;
}

/** The steps of one review block of a card, or the steps in no block, prepared for display. */
export interface StepGroup {
  /** The block's number, or null for the steps in no block. */
  readonly block: number | null;
  /** The group's heading: "Block 5: steps 16 to 18 and 39", or "Not in a block". */
  readonly heading: string;
  /** Whether every step of the group is done. */
  readonly done: boolean;
  /** The group's steps, in card order. */
  readonly steps: readonly NumberedStep[];
}

/**
 * How the page shows a card's steps: as one list, when no step is in a review block, or in
 * review blocks. The end-to-end tests audit each kind (a record over this type).
 */
export type StepsLayout = "one-list" | "in-blocks";

/**
 * Which board a card comes from, on a page that shows two: the board's own (`public`) or the
 * second board a local build is given (`extra`). The end-to-end tests audit each (a record over this type).
 */
export type Origin = "public" | "extra";

/** The badge a card shows of its origin, on a page of two boards. */
export const ORIGIN_LABELS: Readonly<Record<Origin, string>> = { public: "Public", extra: "Extra" };

/** A card prepared for display. */
export interface CardView extends Card {
  /** The board the card comes from, or null on a page that shows one board, where no card says it. */
  readonly origin: Origin | null;
  /** The card's steps with their status (refining `Card.steps`, since `StepWithStatus` extends `Step`): in the `doing` column, the first one not done is in progress. */
  readonly steps: readonly StepWithStatus[];
  /** Number of steps done, out of `steps.length`. */
  readonly doneSteps: number;
  /** Title of the step in progress, or null when there is none (card not in `doing`, no step left, or no step). */
  readonly currentStep: string | null;
  /**
   * The card's steps grouped by review block, by increasing number, and the steps in no block: first when the first of them
   * comes before every step in a block (a card's first steps, done before its blocks began), else last. Empty when no step
   * is in a block.
   */
  readonly groups: readonly StepGroup[];
  /** How the page shows the steps: in blocks exactly when `groups` holds any. */
  readonly layout: StepsLayout;
}

/** A column and its cards, prepared for display. */
export interface ColumnView {
  /** Identifier of the column, as stored. */
  readonly id: ColumnId;
  /** Title of the column, as shown ("In progress" for `doing`). */
  readonly title: string;
  /** The cards of the column, in display order. */
  readonly cards: readonly CardView[];
  /** The first cards of `cards`, always shown: every card, except in the Done column, which shows its {@link DONE_SHOWN} most recent. */
  readonly shown: readonly CardView[];
  /** The rest of `cards`, behind a "Show all" toggle; empty when every card is shown. */
  readonly more: readonly CardView[];
}

/**
 * What the `Board` component receives. Declared here, in TypeScript the policy lints,
 * rather than in the component's frontmatter, which no ESLint configuration reads yet.
 */
export interface BoardProps {
  /** The board to show. */
  readonly view: BoardView;
}

/** The whole board, prepared for display. */
export interface BoardView {
  /** Title of the board, shown as the page heading. */
  readonly title: string;
  /** The columns, in the order of `COLUMNS`, which the page keeps at every width. */
  readonly columns: readonly ColumnView[];
  /** Date of the most recent card update, of either board when the page shows two, or null if the page shows no card. */
  readonly lastUpdated: string | null;
}

/** How many cards the Done column shows before its "Show all" toggle: the most recent ones. */
export const DONE_SHOWN = 5;

/** The steps of a card grouped by review block (see `StepGroup`); empty when no step is in a block. */
function stepGroups(steps: readonly StepWithStatus[]): StepGroup[] {
  const numbered = steps.map((step, i) => ({ ...step, number: i + 1 }));
  const blocks = cardBlocks({ steps });
  if (blocks.length === 0) {
    return [];
  }
  const groups: StepGroup[] = blocks.map((block) => ({
    block: block.block,
    heading: blockLabel(block),
    done: block.done,
    steps: numbered.filter((step) => step.block === block.block),
  }));
  const loose = numbered.filter((step) => step.block === undefined);
  const first = loose[0];
  if (first === undefined) {
    return groups;
  }
  const group = { block: null, heading: "Not in a block", done: loose.every((step) => step.done), steps: loose };
  // A 1-based number against a 0-based index: at most it when the first loose step comes before the first step in a
  // block (a form with no equivalent mutant, as indices compared by `<` would have); the groups are not empty, so a step
  // is in a block.
  return first.number <= numbered.findIndex((step) => step.block !== undefined) ? [group, ...groups] : [...groups, group];
}

/** A card of the page and the board it comes from, or null on a page of one board. */
interface Placed {
  /** The card, as its board holds it. */
  readonly card: Card;
  /** Its board, or null on a page of one board. */
  readonly origin: Origin | null;
}

/** Adds to a card its origin, its step statuses, its count of done steps, the title of the step in progress and its review blocks. */
function toCardView({ card, origin }: Placed): CardView {
  const steps = withStatus(card);
  const groups = stepGroups(steps);
  return {
    ...card,
    origin,
    steps,
    doneSteps: card.steps.filter((step) => step.done).length,
    // Index -1 (nothing in progress) reads `undefined`, hence null.
    currentStep: card.steps[currentStepIndex(card)]?.title ?? null,
    groups,
    layout: groups.length === 0 ? "one-list" : "in-blocks",
  };
}

/**
 * The cards of one column in display order: board order, the board's cards before the second
 * board's, except in the Done column, where the most recently finished come first (latest
 * `updatedAt` first; on the same day, the later in that order first).
 */
function columnCards(placed: readonly Placed[], column: ColumnId): Placed[] {
  const cards = placed.filter(({ card }) => card.column === column);
  if (column !== "done") {
    return cards;
  }
  // Each date, most recent first, then that day's cards, the later in the board first. Dates are ISO
  // (YYYY-MM-DD), so the default sort (by code unit, never through a locale) orders them in time.
  const dates = [...new Set(cards.map(({ card }) => card.updatedAt))].sort().reverse();
  return dates.flatMap((date) => cards.filter(({ card }) => card.updatedAt === date).reverse());
}

/**
 * Prepares the display: cards grouped by column, in the classic kanban order of `COLUMNS`
 * (Later, Next, In progress, Done, from left to right), then in board order, except Done, most
 * recent first, of which only the {@link DONE_SHOWN} first are shown until "Show all". Too narrow for four
 * columns, the page stacks them in that order, the order Tab reaches them in.
 *
 * Given a second board (`extra`), the page shows its cards too, after the board's in each column,
 * each card with its origin; the title is the board's, and the date of the last update is the most
 * recent of both boards' cards. Without one, no card has an origin, and the view is the board's alone.
 */
export function toView(board: Board, extra?: Board): BoardView {
  const placed: Placed[] =
    extra === undefined
      ? board.cards.map((card) => ({ card, origin: null }))
      : [...board.cards.map((card) => ({ card, origin: "public" as const })), ...extra.cards.map((card) => ({ card, origin: "extra" as const }))];
  const columns = COLUMNS.map((col) => {
    const cards = columnCards(placed, col.id).map(toCardView);
    const limit = col.id === "done" ? DONE_SHOWN : cards.length;
    return { id: col.id, title: col.title, cards, shown: cards.slice(0, limit), more: cards.slice(limit) };
  });
  const dates = placed.map(({ card }) => card.updatedAt).sort();
  return {
    title: board.title,
    columns,
    lastUpdated: dates.at(-1) ?? null,
  };
}

/**
 * The page's view of the board file's bytes and of the second board's, or `null` without one:
 * each read by the one reader of the file (`parseBoardBytes`), then {@link toView}.
 * @throws {Error} `parseBoardBytes`'s errors, the board's as they are, the second board's
 *   wrapped in an error saying it is the second board's, its cause kept.
 */
export function pageView(board: Uint8Array, extra: Uint8Array | null): BoardView {
  const own = parseBoardBytes(board);
  if (extra === null) {
    return toView(own);
  }
  let second: Board;
  try {
    second = parseBoardBytes(extra);
  } catch (error) {
    throw new Error(`the second board file is not one the roadmap CLI writes: ${failure(error)}`, { cause: error });
  }
  return toView(own, second);
}
