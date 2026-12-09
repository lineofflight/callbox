// Which agent callbox speaks for, as a card like Herdr's own "finished" toast, in
// the bottom right corner of Herdr's window, where its notifications show: a
// dot, "<Program> speaking" over the agent's space and tab. A kept window,
// empty and 0 by 0, so it takes no room in any layout, waits on `callbox now
// --json --after <n>`, which answers as soon as what callbox is doing changes,
// and opens the card while an agent speaks, but not while you dictate. An agent
// is found by the label it gives itself, its terminal's address, as one on
// another machine does, else by its process. A click on the card shows the
// agent.

import { View, div } from "gpui-kit";
import { h_flex, v_flex } from "gpui-base";
import { agents, terminals, knownAgents, exec, hc, run, theme, settings, props, checking, openOverlay, closeOverlay } from "herdr";

// The window that waits: kept, so it comes back on each start, and with no
// frame, so it shows nothing.
const WINDOW = { mod: "callbox", kind: "window", key: "callbox", keep: true, frame: "none", props: { kept: true } };
// The card's size inside Herdr's frame, which draws its border, corners and
// shadow; with the frame, Herdr's toast's, 340 by 72, in the px it's written
// in; and how far it sits from the window's edges, as the toast does.
const INSIDE = { width: 340, height: 70 };
const CARD = { width: 340, height: 72 };
const INSET = 16;
// How often the card checks the window's corner while it shows, to follow it as
// the window is resized or zoomed.
const FOLLOW_CORNER = 500;
// How long Herdr lets `callbox now` wait, its most: callbox answers within 5 minutes,
// changed or not.
const WAIT = 600000;
// How soon callbox is asked again when it is missing, isn't running or is too old
// to know `now`.
const RETRY = 5000;

// The windows that wait, by the name each gives the card it opens, for the card
// to read who speaks from: the copies of a mod share its module.
const watchers = new Map();
let watched = 0;

// A name as callbox gives it, as claude-code, as a program's: Claude Code, where
// Herdr knows no program by it.
const titled = (name) =>
  String(name ?? "")
    .split(/[-_\s]+/)
    .filter(Boolean)
    .map((word) => word[0].toUpperCase() + word.slice(1))
    .join(" ") || "Agent";

// Where the card's top left goes for it to sit INSET from the bottom right
// corner of Herdr's window, in window pixels, as `at` takes them; null where
// there is no window to measure.
function corner() {
  try {
    const zoom = Number(settings().zoom) || 1;
    const size = globalThis.window.viewport_size();
    // The window in the px the card is written in, which zoom scales.
    const width = size.width / zoom;
    const height = size.height / zoom;
    // Kept in the window where it's narrower or lower than the card.
    return {
      x: Math.max(0, Math.round((width - CARD.width - INSET) * zoom)),
      y: Math.max(0, Math.round((height - CARD.height - INSET) * zoom)),
    };
  } catch {
    return null;
  }
}

// A terminal's own process and the one in front of it, where its record has them.
function pids(record) {
  const front = record?.foreground?.pid;
  if (typeof front !== "number") return null;
  return typeof record.pid === "number" ? [record.pid, front] : [front];
}

// The same, asked of herdr-core.
async function lookup(address) {
  try {
    return pids(JSON.parse((await hc(["get", address, "--json"])).stdout)) ?? [];
  } catch {
    return [];
  }
}

// What `callbox now --json` says, once it has changed since change `n` where there
// is one: { n, dictating, speaking, speaker }, the speaker { pid, name, project }
// and its `folder` and `label` where it has them. Null when callbox is missing, isn't running or
// answers anything else.
async function now(n) {
  try {
    const args = n === null ? ["now", "--json"] : ["now", "--json", "--after", String(n)];
    const out = await exec("callbox", args, { timeout: WAIT });
    const v = out.code === 0 ? JSON.parse(out.stdout) : null;
    return typeof v?.n === "number" ? v : null;
  } catch {
    return null;
  }
}

// One mod, three copies: what mod.open opens, which opens the window that waits
// and goes; that window, empty, which follows callbox; and the card it opens.
export default class CallboxSpeaking extends View {
  init(_props, cx) {
    // Who speaks: { address, name } of an agent Herdr shows, here or on another
    // machine, or { name, project } as callbox names one it doesn't; null for
    // nobody, and while you dictate.
    this.shown = null;
    this.key = "null";
    // The change callbox last said it was at; null until it says, and once it
    // stops answering.
    this.n = null;
    // Each agent terminal's processes, from herdr-core, and the speakers they
    // were last looked up for.
    this.pids = new Map();
    this.looked = new Set();
    // The agents Herdr knows how to start, for the name of one it doesn't show.
    this.known = [];
    // The card's overlay while it shows, where it was opened, and the check
    // that follows the window's corner.
    this.card = null;
    this.at = null;
    this.following = null;
    // The cards waiting for something to change, to draw it.
    this.waiting = [];
    // The window that opened this copy, where it's the card.
    this.from = null;
    if (checking()) return;
    const p = props() ?? {};
    if (p.card) {
      this.from = watchers.get(p.card) ?? null;
      // Its window gone, as when the mod was reloaded: nothing to show.
      if (!this.from) {
        cx.timer.after(0, () => closeOverlay(p.overlay));
        return;
      }
      cx.spawn(async (cx) => {
        for (;;) {
          await this.from.next();
          cx.notify();
        }
      });
      return;
    }
    // mod.open shows the overlay mod.json describes: this reopens as the kept window.
    if (!p.kept) {
      cx.timer.after(0, () => {
        const id = openOverlay(WINDOW);
        if (p.overlay && p.overlay !== id) closeOverlay(p.overlay);
      });
      return;
    }
    this.name = String(++watched);
    watchers.set(this.name, this);
    // The agents here looked up now, ahead of the first to speak.
    cx.spawn(async () => this.lookAll(false));
    cx.spawn(async () => {
      try {
        this.known = await knownAgents();
        this.tell();
      } catch {}
    });
    cx.spawn(async (cx) => {
      for (;;) {
        if (!(await this.ask(cx))) await cx.sleep(RETRY);
      }
    });
  }

  // The card goes with the window, so a reload or a layout switch leaves none.
  async close() {
    this.hide();
    if (this.name) watchers.delete(this.name);
    this.tell();
  }

  // Wakes each card waiting for a change, to draw it again.
  tell() {
    const waiting = this.waiting;
    this.waiting = [];
    for (const wake of waiting) wake();
  }

  // Resolves at the next change.
  next() {
    return new Promise((wake) => this.waiting.push(wake));
  }

  // Opens the card while someone speaks, and has it follow the window's corner;
  // closes it once nobody does.
  show(cx) {
    if (!this.shown) return this.hide();
    if (this.card) return;
    this.open();
    this.following = cx.timer.every(FOLLOW_CORNER, () => {
      const at = corner();
      if (at && (at.x !== this.at?.x || at.y !== this.at?.y)) {
        closeOverlay(this.card);
        this.open();
      }
    });
  }

  // Opens the card at the corner, or in the middle where the window can't be
  // measured.
  open() {
    this.at = corner();
    this.card = openOverlay({ mod: "callbox", kind: "window", ...INSIDE, props: { card: this.name }, ...(this.at ? { at: this.at } : {}) });
  }

  hide() {
    this.following?.cancel();
    this.following = null;
    if (this.card) closeOverlay(this.card);
    this.card = null;
    this.at = null;
  }

  // Waits for callbox to say what it is doing, after the change it last said, and
  // shows it; false when it didn't say.
  async ask(cx) {
    const v = await now(this.n);
    this.n = v?.n ?? null;
    // Nobody, while you dictate: what agents say waits for it, and the menu bar
    // shows the dictation.
    const next = v?.dictating !== true && v?.speaker ? await this.place(v.speaker) : null;
    const key = JSON.stringify(next);
    if (key !== this.key) {
      this.key = key;
      this.shown = next;
      this.show(cx);
      this.tell();
    }
    // Any agent come since, looked up before it speaks: a change meanwhile is
    // still told, at once, by the next wait.
    await this.lookAll(false);
    return v !== null;
  }

  async place(v) {
    const name = String(v.name ?? "agent");
    const labelled = typeof v.label === "string" ? this.labelled(v.label) : null;
    const address = labelled ?? (typeof v.pid === "number" ? await this.find(v.pid) : null);
    if (address) return { address, name };
    const dir = [v.project, v.folder].find((d) => typeof d === "string");
    const project = dir ? dir.split(/[\\/]/).filter(Boolean).pop() : null;
    return { name, project: project ?? null };
  }

  // The agent whose address is `label`, as rig/t3, else the one whose address
  // ends with it after a slash, as rig/t3 for t3.
  labelled(label) {
    const all = agents();
    const hit = all.find((a) => a.address === label) ?? all.find((a) => a.address.endsWith(`/${label}`));
    return hit?.address ?? null;
  }

  // The agent here whose terminal runs `pid`, by its own process or the one in
  // front of it. Where terminals() lacks them, herdr-core was asked ahead, and is
  // asked again for every agent the first time a speaker matches none.
  async find(pid) {
    const here = agents().filter((a) => !a.address.includes("/"));
    const records = new Map(terminals().map((t) => [t.address, t]));
    const runs = (a) => (pids(records.get(a.address)) ?? this.pids.get(a.address) ?? []).includes(pid);
    let hit = here.find(runs);
    if (hit || this.looked.has(pid)) return hit?.address ?? null;
    this.looked.add(pid);
    await this.lookAll(true);
    hit = here.find(runs);
    return hit?.address ?? null;
  }

  // Asks herdr-core, all at once, for the processes of each agent here whose
  // terminal record lacks them: those not asked yet, or with `again` all of them.
  async lookAll(again) {
    const records = new Map(terminals().map((t) => [t.address, t]));
    const asked = agents().filter((a) => !a.address.includes("/") && !pids(records.get(a.address)) && (again || !this.pids.has(a.address)));
    const found = await Promise.all(asked.map((a) => lookup(a.address)));
    asked.forEach((a, i) => this.pids.set(a.address, found[i]));
  }

  // The program Herdr starts as `name`, as claude or claude-code, where it
  // knows one.
  program(name) {
    return this.known.find((p) => name === p.run?.[0] || name === p.key || name.startsWith(`${p.key}-`)) ?? null;
  }

  render(cx) {
    // The window that waits, and what mod.open opens, are empty.
    const w = this.from;
    const s = w?.shown;
    if (!s) return div();
    const a = s.address ? agents().find((x) => x.address === s.address) : null;
    const t = theme();
    // As Herdr's toast names an agent that finished: "Antigravity finished"
    // over "callbox / main".
    const title = `${a?.program?.name || w.program(s.name)?.name || titled(s.name)} speaking`;
    const where = a ? [a.space_name, a.tab_name].filter(Boolean).join(" / ") : s.project ?? "";
    // Herdr's toast, inside the frame Herdr draws around it.
    return h_flex()
      .id("callbox")
      .size_full()
      .px(18)
      .gap(12)
      .items_center()
      .bg(t.popover)
      // It stays in its corner, as a notification does, and is no handle to
      // drag the window by.
      .on_mouse_down("left", (_e, cx) => cx.stop_propagation())
      .when(Boolean(a), (el) => el
        .cursor_pointer()
        .hover((st) => st.bg(t.hover))
        .on_click(() => run("pane.focus", { pane: a.pane })))
      .child(div().size(8).rounded(4).flex_none().bg(t.accent))
      .child(v_flex()
        .flex_1()
        .overflow_hidden()
        .child(div().truncate().font_semibold().text_size(13).text_color(t.foreground).child(title))
        .when(Boolean(where), (el) => el.child(div().truncate().text_size(12).text_color(t.muted).child(where))));
  }
}
