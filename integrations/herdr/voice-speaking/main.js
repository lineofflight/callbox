// Which agent voice is speaking for, in a small box to park over the sidebar: dim
// flat bars while nobody speaks; the agent's icon and name, with dancing bars,
// while one does. A click on the agent shows it; a press elsewhere drags the box.
// It reads `voice status --json`, as voice's menu bar app does.

import { View, div, image, svg } from "gpui-kit";
import { h_flex } from "gpui-base";
import { agents, terminals, exec, hc, run, theme, props, checking, openOverlay, closeOverlay } from "herdr";

// The window it lives in: kept, so it comes back on each start where it was dropped.
const WINDOW = { mod: "voice-speaking", kind: "window", key: "voice-speaking", keep: true, frame: "none", props: { kept: true } };
// How often voice is asked while it may be speaking for an agent here: while one
// works, for a while after one changes status, and while voice says it speaks.
const POLL = 500;
const AFTER = 15000;
// Each bar's period while an agent speaks, so they dance out of step. Decoration:
// they don't follow the audio.
const BARS = [520, 380, 610, 450, 340];

// Drops what an agent puts before its title, as the agents list does: a status
// glyph or spinner and the separator after it, and Codex's "[ ! ] " mark.
const clean = (s) => (s ?? "").replace(/^[^\p{L}\p{N}\p{Ps}\p{Pi}]+/u, "").replace(/^\[ [!.] \] /, "").trim();

// The agent as the agents list names it: its space, then its tab where someone
// named it, else its title where that says more than the program's name.
function label(a) {
  const title = clean(a.title);
  const path = /^[~/]|^[A-Za-z]:\\/.test((a.title ?? "").replace(/^[^\p{L}\p{N}~/]+/u, ""));
  const telling = title && title !== a.address && title !== a.program?.name && title.toLowerCase() !== a.program?.key && !path && !title.includes("@");
  const more = !/^\d+$/.test(a.tab_name ?? "") ? a.tab_name : telling ? title : null;
  const parts = [a.space_name, more].filter(Boolean);
  if (parts[0] === parts[1]) parts.pop();
  return parts.join(" · ") || a.program?.name || a.address;
}

// The agent's icon from the app's program table: a one-color glyph or a picture.
function icon(p, size, color) {
  if (!p?.icon) return null;
  return p.tint ? svg(p.icon).size(size).flex_none().text_color(color) : image(p.icon).w(size).h(size).flex_none();
}

function bars(t, speaking) {
  return h_flex()
    .h(16)
    .gap(2)
    .flex_none()
    .items_center()
    .children(BARS.map((period, i) => {
      const bar = div().id(`bar-${i}`).w(3).h(3).rounded(1.5).bg(speaking ? t.accent : t.dim);
      return speaking ? bar.loop("height", { from: 3, to: i % 2 ? 11 : 15, period }) : bar;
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

// Speech's part of `voice status --json`; null when voice is missing, isn't
// running or answers anything else.
async function speech() {
  try {
    const out = await exec("voice", ["status", "--json"], { timeout: 2000 });
    return JSON.parse(out.stdout)?.speech ?? null;
  } catch {
    return null;
  }
}

export default class VoiceSpeaking extends View {
  init(_props, cx) {
    // Who speaks: { address } of an agent here, or { name, project } as voice
    // names one elsewhere; null for nobody.
    this.shown = null;
    this.key = "null";
    this.speaking = false;
    this.working = false;
    this.statuses = new Map();
    this.changedAt = 0;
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
    cx.spawn(async (cx) => {
      for (;;) {
        await cx.sleep(POLL);
        if (this.speaking || this.working || Date.now() - this.changedAt < AFTER) await this.ask(cx);
      }
    });
  }

  // Notes whether an agent here works, and when one last changed status.
  notice() {
    if (checking()) return;
    const now = new Map(agents().map((a) => [a.address, a.status]));
    for (const [address, status] of now) {
      if (this.statuses.get(address) !== status) this.changedAt = Date.now();
    }
    this.statuses = now;
    this.working = [...now.values()].includes("working");
  }

  async ask(cx) {
    const s = await speech();
    this.speaking = s?.speaking === true;
    const v = (Array.isArray(s?.agents) ? s.agents : []).find((a) => a?.speaking === true);
    const next = v ? await this.place(v) : null;
    const key = JSON.stringify(next);
    if (key === this.key) return;
    this.key = key;
    this.shown = next;
    cx.notify();
  }

  async place(v) {
    const address = typeof v.pid === "number" ? await this.find(v.pid) : null;
    if (address) return { address };
    const project = typeof v.project === "string" ? v.project.split(/[\\/]/).filter(Boolean).pop() : null;
    return { name: String(v.name ?? "agent"), project: project ?? null };
  }

  // The agent here whose terminal runs `pid`, by its own process or the one in
  // front of it. Where terminals() lacks them, herdr-core is asked, again for
  // every agent the first time a speaker matches none.
  async find(pid) {
    const here = agents().filter((a) => !a.address.includes("/"));
    const records = new Map(terminals().map((t) => [t.address, t]));
    const runs = (a) => (pids(records.get(a.address)) ?? this.pids.get(a.address) ?? []).includes(pid);
    let hit = here.find(runs);
    if (hit || this.looked.has(pid)) return hit?.address ?? null;
    this.looked.add(pid);
    for (const a of here) {
      if (!pids(records.get(a.address))) this.pids.set(a.address, await lookup(a.address));
    }
    hit = here.find(runs);
    return hit?.address ?? null;
  }

  render(cx) {
    this.notice();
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
    if (!a && !s?.name) return box.justify_center().child(bars(t, false));
    const pic = a ? icon(a.program, 14, t.foreground) : null;
    const who = h_flex()
      .id("voice-speaking-agent")
      .flex_1()
      .min_w(0)
      .h_full()
      .gap(7)
      .items_center()
      .when(Boolean(pic), (el) => el.child(pic))
      .child(div().min_w(0).truncate().text_color(a ? t.foreground : t.muted).child(a ? label(a) : [s.name, s.project].filter(Boolean).join(" · ")))
      // Pressed, the agent is a button, not a handle to drag the box by.
      .when(Boolean(a), (el) => el
        .cursor_pointer()
        .on_mouse_down("left", (_e, cx) => cx.stop_propagation())
        .on_click(() => run("pane.focus", { pane: a.pane })));
    return box.child(who).child(bars(t, true));
  }
}
