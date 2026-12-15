import { describe, expect, it } from "vitest";
import { serializeBoard, UnwrittenBoardError, type Board, type Card } from "../src/lib/board.ts";
import { DONE_SHOWN, ORIGIN_LABELS, pageView, toView } from "../src/lib/view.ts";

/** Builds a card with id `id` in `column`, last updated `updatedAt`, and no steps. */
function card(id: number, column: Card["column"], updatedAt: string): Card {
  return { id, title: `C${String(id)}`, description: "", column, milestone: "", createdAt: "2026-01-01", updatedAt, steps: [] };
}

/** The view expected for a card without steps: the card plus empty step fields. */
function plain(source: Card | undefined): unknown {
  return { ...source, origin: null, steps: [], doneSteps: 0, currentStep: null, groups: [], layout: "one-list" };
}

describe("toView", () => {
  it("adds step statuses and the done count to each card", () => {
    const steps = [
      { title: "A", done: true },
      { title: "B", done: false },
      { title: "C", done: true },
      { title: "D", done: false },
    ];
    const board: Board = { version: 1, title: "P", nextId: 2, cards: [{ ...card(1, "doing", "2026-11-01"), steps }] };
    const view = toView(board).columns[2]?.cards[0];
    expect(view?.steps).toEqual([
      { title: "A", done: true, status: "done" },
      { title: "B", done: false, status: "doing" },
      { title: "C", done: true, status: "done" },
      { title: "D", done: false, status: "todo" },
    ]);
    expect(view?.doneSteps).toBe(2);
    expect(view?.currentStep).toBe("B");
  });

  it("has no current step when every step is done or there is none", () => {
    const allDone: Board = {
      version: 1,
      title: "P",
      nextId: 2,
      cards: [{ ...card(1, "doing", "2026-11-01"), steps: [{ title: "A", done: true }] }],
    };
    expect(toView(allDone).columns[2]?.cards[0]?.currentStep).toBeNull();
    expect(toView({ ...allDone, cards: [card(1, "doing", "2026-11-01")] }).columns[2]?.cards[0]?.currentStep).toBeNull();
  });

  it("has no current step outside the In progress column", () => {
    const steps = [
      { title: "A", done: true },
      { title: "B", done: false },
    ];
    const waiting: Board = { version: 1, title: "P", nextId: 2, cards: [{ ...card(1, "next", "2026-11-01"), steps }] };
    const view = toView(waiting).columns[1]?.cards[0];
    expect(view?.currentStep).toBeNull();
    expect(view?.steps.map((step) => step.status)).toEqual(["done", "todo"]);
    expect(view?.doneSteps).toBe(1);
  });

  it("has no step groups when no step is in a block", () => {
    const steps = [{ title: "A", done: true }];
    const board: Board = { version: 1, title: "P", nextId: 2, cards: [{ ...card(1, "doing", "2026-11-01"), steps }] };
    expect(toView(board).columns[2]?.cards[0]?.groups).toEqual([]);
    expect(toView(board).columns[2]?.cards[0]?.layout).toBe("one-list");
  });

  it("lays out in review blocks a card with a step in a block", () => {
    const steps = [{ title: "A", done: true }, { title: "B", done: false, block: 1 }];
    const board: Board = { version: 1, title: "P", nextId: 2, cards: [{ ...card(1, "doing", "2026-11-01"), steps }] };
    expect(toView(board).columns[2]?.cards[0]?.layout).toBe("in-blocks");
  });

  it("groups steps by review block, by increasing number, and the steps in no block first or last, each with its number and status", () => {
    const steps = [
      { title: "A", done: true, block: 2 },
      { title: "B", done: true, block: 1 },
      { title: "C", done: false },
      { title: "D", done: false, block: 2 },
      { title: "E", done: true, block: 2 },
      { title: "F", done: true },
    ];
    const board: Board = { version: 1, title: "P", nextId: 2, cards: [{ ...card(1, "doing", "2026-11-01"), steps }] };
    expect(toView(board).columns[2]?.cards[0]?.groups).toEqual([
      { block: 1, heading: "Block 1: step 2", done: true, steps: [{ title: "B", done: true, block: 1, status: "done", number: 2 }] },
      {
        block: 2,
        heading: "Block 2: steps 1, 4 and 5",
        done: false,
        steps: [
          { title: "A", done: true, block: 2, status: "done", number: 1 },
          { title: "D", done: false, block: 2, status: "doing", number: 4 },
          { title: "E", done: true, block: 2, status: "done", number: 5 },
        ],
      },
      {
        block: null,
        heading: "Not in a block",
        done: false,
        steps: [
          { title: "C", done: false, status: "todo", number: 3 },
          { title: "F", done: true, status: "done", number: 6 },
        ],
      },
    ]);
    // The step in progress is the open block's, before the step in no block that comes first in the card.
    expect(toView(board).columns[2]?.cards[0]?.currentStep).toBe("D");
    const first = [
      { title: "A", done: true },
      { title: "B", done: true },
      { title: "C", done: false, block: 1 },
      { title: "D", done: false },
    ];
    expect(toView({ ...board, cards: [{ ...card(1, "doing", "2026-11-01"), steps: first }] }).columns[2]?.cards[0]?.groups).toEqual([
      {
        block: null,
        heading: "Not in a block",
        done: false,
        steps: [
          { title: "A", done: true, status: "done", number: 1 },
          { title: "B", done: true, status: "done", number: 2 },
          { title: "D", done: false, status: "todo", number: 4 },
        ],
      },
      { block: 1, heading: "Block 1: step 3", done: false, steps: [{ title: "C", done: false, block: 1, status: "doing", number: 3 }] },
    ]);
    const before = [
      { title: "A", done: true },
      { title: "B", done: true, block: 1 },
    ];
    expect(toView({ ...board, cards: [{ ...card(1, "doing", "2026-11-01"), steps: before }] }).columns[2]?.cards[0]?.groups).toEqual([
      { block: null, heading: "Not in a block", done: true, steps: [{ title: "A", done: true, status: "done", number: 1 }] },
      { block: 1, heading: "Block 1: step 2", done: true, steps: [{ title: "B", done: true, block: 1, status: "done", number: 2 }] },
    ]);
    const after = [
      { title: "A", done: false, block: 1 },
      { title: "B", done: true },
    ];
    expect(toView({ ...board, cards: [{ ...card(1, "doing", "2026-11-01"), steps: after }] }).columns[2]?.cards[0]?.groups).toEqual([
      { block: 1, heading: "Block 1: step 1", done: false, steps: [{ title: "A", done: false, block: 1, status: "doing", number: 1 }] },
      { block: null, heading: "Not in a block", done: true, steps: [{ title: "B", done: true, status: "done", number: 2 }] },
    ]);
    const allIn = { ...board, cards: [{ ...card(1, "next", "2026-11-01"), steps: [{ title: "A", done: false, block: 1 }] }] };
    expect(toView(allIn).columns[1]?.cards[0]?.groups).toEqual([
      { block: 1, heading: "Block 1: step 1", done: false, steps: [{ title: "A", done: false, block: 1, status: "todo", number: 1 }] },
    ]);
  });

  it("groups cards by column, in classic kanban order, then in board order", () => {
    const cards = [
      card(1, "done", "2026-11-03"),
      card(2, "next", "2026-11-09"),
      card(3, "done", "2026-11-01"),
      card(4, "doing", "2026-11-05"),
      card(5, "later", "2026-11-02"),
    ];
    const board: Board = { version: 1, title: "P", nextId: 6, cards };
    /** A column whose cards are all shown. */
    const column = (id: string, title: string, list: unknown[]): unknown => ({ id, title, cards: list, shown: list, more: [] });
    expect(toView(board)).toEqual({
      title: "P",
      columns: [
        column("later", "Later", [plain(cards[4])]),
        column("next", "Next", [plain(cards[1])]),
        column("doing", "In progress", [plain(cards[3])]),
        column("done", "Done", [plain(cards[0]), plain(cards[2])]),
      ],
      lastUpdated: "2026-11-09",
    });
  });

  it("keeps board order outside Done, whatever the dates", () => {
    const board: Board = { version: 1, title: "P", nextId: 4, cards: [card(1, "next", "2026-11-01"), card(2, "next", "2026-11-09"), card(3, "next", "2026-11-05")] };
    expect(toView(board).columns[1]?.cards.map((item) => item.id)).toStrictEqual([1, 2, 3]);
  });

  it("orders Done most recent first, the later in the board first on the same day", () => {
    const board: Board = {
      version: 1,
      title: "P",
      nextId: 6,
      cards: [card(1, "done", "2026-11-02"), card(2, "done", "2026-11-09"), card(3, "done", "2026-11-02"), card(4, "done", "2026-10-30"), card(5, "done", "2026-11-09")],
    };
    expect(toView(board).columns[3]?.cards.map((item) => item.id)).toStrictEqual([5, 2, 3, 1, 4]);
  });

  it("shows the five most recent Done cards and puts the rest behind Show all", () => {
    // The limit is a fixed fact of the page: literal, so that a changed constant fails here.
    expect(DONE_SHOWN).toBe(5);
    const days = ["01", "02", "03", "04", "05", "06", "07"];
    const done = days.map((day, index) => card(index + 1, "done", `2026-11-${day}`));
    const board: Board = { version: 1, title: "P", nextId: 9, cards: [...done, card(8, "later", "2026-11-01")] };
    const [later, , , doneColumn] = toView(board).columns;
    expect(doneColumn?.cards.map((item) => item.id)).toStrictEqual([7, 6, 5, 4, 3, 2, 1]);
    expect(doneColumn?.shown.map((item) => item.id)).toStrictEqual([7, 6, 5, 4, 3]);
    expect(doneColumn?.more.map((item) => item.id)).toStrictEqual([2, 1]);
    // At exactly the limit, nothing is hidden; other columns never hide anything.
    const five: Board = { version: 1, title: "P", nextId: 6, cards: done.slice(0, 5) };
    expect(toView(five).columns[3]?.more).toStrictEqual([]);
    expect(toView(five).columns[3]?.shown).toHaveLength(5);
    const six: Board = { version: 1, title: "P", nextId: 7, cards: done.slice(0, 6) };
    expect(toView(six).columns[3]?.more.map((item) => item.id)).toStrictEqual([1]);
    const many: Board = { version: 1, title: "P", nextId: 9, cards: days.map((day, index) => card(index + 1, "later", `2026-11-${day}`)) };
    expect(toView(many).columns[0]?.shown).toHaveLength(7);
    expect(toView(many).columns[0]?.more).toStrictEqual([]);
    expect(later?.shown.map((item) => item.id)).toStrictEqual([8]);
  });

  it("takes the most recent date even when it is not last", () => {
    const board: Board = {
      version: 1,
      title: "P",
      nextId: 3,
      cards: [card(1, "later", "2026-12-01"), card(2, "later", "2026-02-01")],
    };
    expect(toView(board).lastUpdated).toBe("2026-12-01");
  });

  it("handles an empty board", () => {
    const view = toView({ version: 1, title: "P", nextId: 1, cards: [] });
    expect(view.lastUpdated).toBeNull();
    expect(view.columns.map((column) => [column.cards, column.shown, column.more])).toStrictEqual(Array.from({ length: 4 }, () => [[], [], []]));
  });
});

/** The board titled `title` holding `cards`. */
function boardOf(title: string, cards: Card[]): Board {
  return { version: 1, title, nextId: 100, cards };
}

/** The ids and origins of each column's cards, in display order, as `id:origin`. */
function placement(view: ReturnType<typeof toView>): string[][] {
  return view.columns.map((column) => column.cards.map((shown) => `${String(shown.id)}:${String(shown.origin)}`));
}

describe("toView with a second board", () => {
  it("shows the second board's cards after the board's in each column, each card with its origin, under the board's title", () => {
    const own = boardOf("Own", [card(1, "next", "2026-11-01"), card(2, "later", "2026-11-01"), card(3, "next", "2026-11-02")]);
    // The same ids as the board's: two boards number their cards alike.
    const extra = boardOf("Second", [card(1, "next", "2026-11-03"), card(3, "doing", "2026-11-01"), card(2, "next", "2026-11-01")]);
    const view = toView(own, extra);
    expect(view.title).toBe("Own");
    expect(placement(view)).toStrictEqual([["2:public"], ["1:public", "3:public", "1:extra", "2:extra"], ["3:extra"], []]);
    expect(view.lastUpdated).toBe("2026-11-03");
  });

  it("orders the Done column of both boards together, most recent first, the later in board order first on a day", () => {
    const own = boardOf("Own", [card(1, "done", "2026-11-02"), card(2, "done", "2026-11-04"), card(3, "done", "2026-11-02")]);
    const extra = boardOf("Second", [card(1, "done", "2026-11-02"), card(2, "done", "2026-11-03")]);
    expect(placement(toView(own, extra))[3]).toStrictEqual(["2:public", "2:extra", "1:extra", "3:public", "1:public"]);
  });

  it("dates the page by the second board's latest card when it is the latest, and by the board's otherwise", () => {
    const own = boardOf("Own", [card(1, "next", "2026-11-05")]);
    expect(toView(own, boardOf("Second", [card(1, "next", "2026-11-04")])).lastUpdated).toBe("2026-11-05");
    expect(toView(own, boardOf("Second", [card(1, "next", "2026-11-06")])).lastUpdated).toBe("2026-11-06");
    expect(toView(boardOf("Own", []), boardOf("Second", [card(1, "next", "2026-11-06")])).lastUpdated).toBe("2026-11-06");
  });

  it("marks every card of a board with an empty second board, and none without a second board", () => {
    const own = boardOf("Own", [card(1, "next", "2026-11-01"), card(2, "done", "2026-11-01")]);
    expect(placement(toView(own, boardOf("Second", [])))).toStrictEqual([[], ["1:public"], [], ["2:public"]]);
    expect(placement(toView(own))).toStrictEqual([[], ["1:null"], [], ["2:null"]]);
    expect(placement(toView(own, undefined))).toStrictEqual([[], ["1:null"], [], ["2:null"]]);
  });

  it("labels each origin in words", () => {
    expect(ORIGIN_LABELS).toStrictEqual({ public: "Public", extra: "Extra" });
  });
});

describe("pageView", () => {
  /** The bytes the CLI writes for `board`. */
  const bytes = (board: Board): Uint8Array => new TextEncoder().encode(serializeBoard(board));
  const own = boardOf("Own", [card(1, "next", "2026-11-01")]);
  const extra = boardOf("Second", [card(1, "doing", "2026-11-02")]);

  it("reads the board alone without a second board, as toView shows it", () => {
    expect(pageView(bytes(own), null)).toStrictEqual(toView(own));
  });

  it("reads both boards when given a second one", () => {
    expect(pageView(bytes(own), bytes(extra))).toStrictEqual(toView(own, extra));
  });

  it("passes the board's own error through as it is", () => {
    expect(() => pageView(new Uint8Array([0xff]), bytes(extra))).toThrow(new UnwrittenBoardError("not UTF-8 text"));
  });

  it("says that an error is the second board's, its cause kept", () => {
    let thrown: unknown;
    try {
      pageView(bytes(own), new Uint8Array([0xff]));
    } catch (error) {
      thrown = error;
    }
    expect(thrown).toStrictEqual(new Error("the second board file is not one the roadmap CLI writes: UnwrittenBoardError: not UTF-8 text"));
    expect(Reflect.get(Object(thrown), "cause")).toStrictEqual(new UnwrittenBoardError("not UTF-8 text"));
  });
});
