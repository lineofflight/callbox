// Who voice hears or speaks for, in a small box to park over the sidebar: dim
// flat bars while nobody does; "Dictating", with red bars, while you dictate; an
// agent's icon and space, with dancing bars, and its title under them, while it
// speaks. A click on the agent shows it; a press elsewhere drags the box. It reads `voice status --json`, as
// voice's menu bar app does.

import { View, div, image, svg } from "gpui-kit";
import { h_flex, v_flex } from "gpui-base";
import { agents, terminals, exec, hc, run, theme, props, checking, openOverlay, closeOverlay } from "herdr";

// The window it lives in: kept, so it comes back on each start where it was dropped.
const WINDOW = { mod: "voice-speaking", kind: "window", key: "voice-speaking", keep: true, frame: "none", props: { kept: true } };
// How often voice is asked: a dictation starts at any time, so always.
const POLL = 500;
// Each bar's period while someone speaks, so they dance out of step. Decoration:
// they don't follow the audio.
const BARS = [520, 380, 610, 450, 340];

// Drops what an agent puts before its title, as the agents list does: a status
// glyph or spinner and the separator after it, and Codex's "[ ! ] " mark.
const clean = (s) => (s ?? "").replace(/^[^\p{L}\p{N}\p{Ps}\p{Pi}]+/u, "").replace(/^\[ [!.] \] /, "").trim();

// The agent as the agents list names it, in two lines: its space, and under it
// its tab where someone named it, else its title where that says more than the
// program's name.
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

// The bars in `color`: flat while nobody speaks, dancing while someone does.
function bars(color, dancing) {
  return h_flex()
    .h(16)
    .gap(2)
    .flex_none()
    .items_center()
    .children(BARS.map((period, i) => {
      const bar = div().id(`bar-${i}`).w(3).h(3).rounded(1.5).bg(color);
      return dancing ? bar.loop("height", { from: 3, to: i % 2 ? 11 : 15, period }) : bar;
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

// What `voice status --json` says; null when voice is missing, isn't running or
// answers anything else.
async function status() {
  try {
    const out = await exec("voice", ["status", "--json"], { timeout: 2000 });
    return JSON.parse(out.stdout);
  } catch {
    return null;
  }
}

export default class VoiceSpeaking extends View {
  init(_props, cx) {
    // Who is heard: { you } while you dictate, { address } of an agent here, or
    // { name, project } as voice names one elsewhere; null for nobody.
    this.shown = null;
    this.key = "null";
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
        await this.ask(cx);
      }
    });
  }

  async ask(cx) {
    const s = await status();
    const said = s?.speech?.agents;
    const v = (Array.isArray(said) ? said : []).find((a) => a?.speaking === true);
    // A dictation comes first: what agents say waits for it.
    const next = s?.daemon?.dictation?.recording === true ? { you: true } : v ? await this.place(v) : null;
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
    if (this.launcher) return div();
    const t = theme();
    const s = this.shown;
    const a = s?.address ? agents().find((x) => x.address === s.address) : null;
    // One height whatever it shows, so the window never jumps.
    const box = v_flex()
      .id("voice-speaking")
      .w(180)
      .h(44)
      .px(10)
      .gap(1)
      .justify_center()
      .bg(t.chrome)
      .border(1)
      .border_color(t.border)
      .rounded(8)
      .text_size(12.5);
    const row = () => h_flex().h(16).gap(7).items_center();
    if (s?.you) return box.child(row().child(div().flex_1().min_w(0).truncate().text_color(t.foreground).child("Dictating")).child(bars(t.ansi1, true)));
    if (!a && !s?.name) return box.child(row().justify_center().child(bars(t.dim, false)));
    const pic = a ? icon(a.program, 14, t.foreground) : null;
    const [name, more] = a ? label(a) : [s.name, s.project];
    // Pressed, the agent is a button, not a handle to drag the box by.
    const button = (el) => (a
      ? el.cursor_pointer().on_mouse_down("left", (_e, cx) => cx.stop_propagation()).on_click(() => run("pane.focus", { pane: a.pane }))
      : el);
    return box
      .child(row()
        .child(button(h_flex().id("voice-speaking-agent").flex_1().min_w(0).gap(7).items_center()
          .when(Boolean(pic), (el) => el.child(pic))
          .child(div().min_w(0).truncate().text_color(a ? t.foreground : t.muted).child(name))))
        .child(bars(t.accent, true)))
      .when(Boolean(more), (el) => el.child(button(div().id("voice-speaking-title").min_w(0).pl(pic ? 21 : 0).truncate().text_size(11).text_color(t.muted).child(more))));
  }
}
