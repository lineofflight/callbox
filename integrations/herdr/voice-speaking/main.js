// Who voice hears or speaks for, in a small box to park over the sidebar: three
// dim dots while nobody does; "Dictating", with a red mark, while you dictate; an
// agent's icon, space and title, with the mark moving, while it speaks. An agent
// is found by the label it gives itself, its terminal's address, as one on
// another machine does, else by its process. A click on the agent shows it; a
// press elsewhere drags the box. It waits on `voice now --json --after <n>`, which
// answers as soon as what voice is doing changes.

import { View, div, image, svg } from "gpui-kit";
import { h_flex } from "gpui-base";
import { agents, terminals, exec, hc, run, theme, props, checking, openOverlay, closeOverlay } from "herdr";

// The window it lives in: kept, so it comes back on each start where it was dropped.
const WINDOW = { mod: "voice-speaking", kind: "window", key: "voice-speaking", keep: true, frame: "none", props: { kept: true } };
// How long Herdr lets `voice now` wait, its most: voice answers within 5 minutes,
// changed or not.
const WAIT = 600000;
// How soon voice is asked again when it is missing, isn't running or is too old
// to know `now`.
const RETRY = 5000;
// The mark of something being heard, the size of Herdr's own spinner: three bars,
// each with its own period so they move out of step. They don't follow the audio.
const BARS = [520, 380, 610];

// Drops what an agent puts before its title, as the agents list does: a status
// glyph or spinner and the separator after it, and Codex's "[ ! ] " mark.
const clean = (s) => (s ?? "").replace(/^[^\p{L}\p{N}\p{Ps}\p{Pi}]+/u, "").replace(/^\[ [!.] \] /, "").trim();

// The agent as the agents list names it: its space, and its tab where someone
// named it, else its title where that says more than the program's name.
function label(a) {
  const title = clean(a.title);
  const path = /^[~/]|^[A-Za-z]:\\/.test((a.title ?? "").replace(/^[^\p{L}\p{N}~/]+/u, ""));
  const telling = title && title !== a.address && title !== a.program?.name && title.toLowerCase() !== a.program?.key && !path && !title.includes("@");
  const more = !/^\d+$/.test(a.tab_name ?? "") ? a.tab_name : telling ? title : null;
  const space = a.space_name || more || a.program?.name || a.address;
  return [space, more && more !== space ? more : null];
}

// The agent's icon from the app's program table: a one-color glyph or a picture.
function icon(p, size, color) {
  if (!p?.icon) return null;
  return p.tint ? svg(p.icon).size(size).flex_none().text_color(color) : image(p.icon).w(size).h(size).flex_none();
}

// The mark in `color`: three dots while nobody is heard, moving bars while
// someone is.
function bars(color, moving) {
  return h_flex()
    .size(12)
    .gap(2)
    .flex_none()
    .items_center()
    .justify_center()
    .children(BARS.map((period, i) => {
      const bar = div().id(`bar-${i}`).w(2).h(2).rounded(1).bg(color);
      return moving ? bar.loop("height", { from: 3, to: i === 1 ? 12 : 9, period }) : bar;
    }));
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

// What `voice now --json` says, once it has changed since change `n` where there
// is one: { n, dictating, speaking, speaker }, the speaker { pid, name, project }
// and its `label` where it gives one. Null when voice is missing, isn't running or
// answers anything else.
async function now(n) {
  try {
    const args = n === null ? ["now", "--json"] : ["now", "--json", "--after", String(n)];
    const out = await exec("voice", args, { timeout: WAIT });
    const v = out.code === 0 ? JSON.parse(out.stdout) : null;
    return typeof v?.n === "number" ? v : null;
  } catch {
    return null;
  }
}

export default class VoiceSpeaking extends View {
  init(_props, cx) {
    // Who is heard: { you } while you dictate, { address } of an agent Herdr
    // shows, here or on another machine, or { name, project } as voice names one
    // it doesn't; null for nobody.
    this.shown = null;
    this.key = "null";
    // The change voice last said it was at; null until it says, and once it
    // stops answering.
    this.n = null;
    // Each agent terminal's processes, from herdr-core, and the speakers they
    // were last looked up for.
    this.pids = new Map();
    this.looked = new Set();
    if (checking()) return;
    const p = props() ?? {};
    // mod.open shows the overlay mod.json describes: this reopens as the kept window.
    this.launcher = !p.kept;
    if (this.launcher) {
      cx.timer.after(0, () => {
        const id = openOverlay(WINDOW);
        if (p.overlay && p.overlay !== id) closeOverlay(p.overlay);
      });
      return;
    }
    // The agents here looked up now, ahead of the first to speak.
    cx.spawn(async () => this.lookAll(false));
    cx.spawn(async (cx) => {
      for (;;) {
        if (!(await this.ask(cx))) await cx.sleep(RETRY);
      }
    });
  }

  // Waits for voice to say what it is doing, after the change it last said, and
  // shows it; false when it didn't say.
  async ask(cx) {
    const v = await now(this.n);
    this.n = v?.n ?? null;
    // A dictation comes first: what agents say waits for it.
    const next = v?.dictating === true ? { you: true } : v?.speaker ? await this.place(v.speaker) : null;
    const key = JSON.stringify(next);
    if (key !== this.key) {
      this.key = key;
      this.shown = next;
      cx.notify();
    }
    // Any agent come since, looked up before it speaks: a change meanwhile is
    // still told, at once, by the next wait.
    await this.lookAll(false);
    return v !== null;
  }

  async place(v) {
    const labelled = typeof v.label === "string" ? this.labelled(v.label) : null;
    const address = labelled ?? (typeof v.pid === "number" ? await this.find(v.pid) : null);
    if (address) return { address };
    const project = typeof v.project === "string" ? v.project.split(/[\\/]/).filter(Boolean).pop() : null;
    return { name: String(v.name ?? "agent"), project: project ?? null };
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

  render(cx) {
    if (this.launcher) return div();
    const t = theme();
    const s = this.shown;
    const a = s?.address ? agents().find((x) => x.address === s.address) : null;
    const box = h_flex()
      .id("voice-speaking")
      .w(180)
      .h(36)
      .px(10)
      .gap(8)
      .items_center()
      .bg(t.chrome)
      .border(1)
      .border_color(t.border)
      .rounded(8)
      .text_size(12.5);
    if (s?.you) return box.child(div().flex_1().min_w(0).truncate().text_color(t.foreground).child("Dictating")).child(bars(t.ansi1, true));
    if (!a && !s?.name) return box.justify_center().child(bars(t.dim, false));
    const pic = a ? icon(a.program, 14, t.foreground) : null;
    const [name, more] = a ? label(a) : [s.name, s.project];
    const who = h_flex()
      .id("voice-speaking-agent")
      .flex_1()
      .min_w(0)
      .h_full()
      .gap(8)
      .items_center()
      .when(Boolean(pic), (el) => el.child(pic))
      // As a row of the spaces list: the space on the left, kept whole where it
      // can be, and on the right, smaller and dimmer, the title in what is left.
      .child(div().flex_none().max_w(92).truncate().text_size(13).text_color(a ? t.foreground : t.muted).child(name))
      .child(h_flex().flex_1().min_w(0).justify_end().text_size(11.5).text_color(t.dim)
        .when(Boolean(more), (el) => el.child(div().min_w(0).truncate().child(more))))
      // Pressed, the agent is a button, not a handle to drag the box by.
      .when(Boolean(a), (el) => el
        .cursor_pointer()
        .on_mouse_down("left", (_e, cx) => cx.stop_propagation())
        .on_click(() => run("pane.focus", { pane: a.pane })));
    return box.child(who).child(bars(t.accent, true));
  }
}
