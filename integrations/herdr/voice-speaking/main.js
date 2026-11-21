// Who voice hears or speaks for, in a small box to park over the sidebar: a dim
// mark while nobody does; "Dictating", over the agent you dictate to, with a red
// mark pulsing, while you dictate; "Speaking", over the agent's icon, space and
// title, while it speaks. An agent is found by the label it gives itself, its
// terminal's address, as one on another machine does, else by its process. A
// click on the agent shows it; a press elsewhere drags the box. It waits on `voice now --json --after <n>`, which
// answers as soon as what voice is doing changes.

import { View, div, image, svg } from "gpui-kit";
import { h_flex, v_flex } from "gpui-base";
import { agents, terminals, knownAgents, window as app, exec, hc, run, theme, props, checking, openOverlay, closeOverlay } from "herdr";

// The window it lives in: kept, so it comes back on each start where it was dropped.
const WINDOW = { mod: "voice-speaking", kind: "window", key: "voice-speaking", keep: true, frame: "none", props: { kept: true } };
// How long Herdr lets `voice now` wait, its most: voice answers within 5 minutes,
// changed or not.
const WAIT = 600000;
// How soon voice is asked again when it is missing, isn't running or is too old
// to know `now`.
const RETRY = 5000;
// The mark of something being heard: a round speaker in its case, from the
// front, in pictures with their own shading, lit from the top left: a thin dark
// surround, and the cone, a hollow, light where it faces the light. The case and
// the surround stay still; the cone and the dome on it move as the one piece
// they are, out and back, seen from the front as a little larger. The cone takes
// a little of the color of what is heard. It doesn't follow the audio.
const [CASE, FRAME, PISTON, CONE] = ["case", "frame", "piston", "cone"].map((part) => `mods/voice-speaking/speaker-${part}.svg`);
// The case, the speaker set in it, and the cone in that, at rest.
const BOX = 24;
const SPEAKER = 20;
const REST = SPEAKER * 0.8;
// A kick, as a bass note gives one: the cone at rest most of the time, out by
// KICK at its edge and back again once every BEAT ms.
const KICK = 0.45;
const BEAT = 1240;
// How strongly it shows while nobody is heard and while someone is, and how much
// of the color the cone takes: little, so it stays the grey thing it is.
const QUIET = 0.55;
const HEARD = 0.8;
const TINT = 0.3;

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

// The mark: the speaker alone, dimmed and still, while nobody is heard; while
// someone is, its cone tinted in `color` and moving.
function mark(color, moving) {
  const edge = (BOX - SPEAKER) / 2;
  const at = (BOX - REST) / 2;
  const piston = div().id("speaker-piston").absolute().top(at).left(at).w(REST).h(REST)
    .child(image(PISTON).absolute().top(0).left(0).size_full());
  const box = div()
    .relative()
    .size(BOX)
    .flex_none()
    .child(image(CASE).absolute().top(0).left(0).w(BOX).h(BOX))
    .child(image(FRAME).absolute().top(edge).left(edge).w(SPEAKER).h(SPEAKER));
  if (!moving) return box.opacity(QUIET).child(piston);
  const kick = (rest, by) => ({ from: rest, to: rest + by, period: BEAT, easing: "ease-in" });
  return box
    .opacity(HEARD)
    .child(piston
      .child(svg(CONE).absolute().top(0).left(0).size_full().text_color(color).opacity(TINT))
      .loop("width", kick(REST, 2 * KICK))
      .loop("height", kick(REST, 2 * KICK))
      .loop("left", kick(at, -KICK))
      .loop("top", kick(at, -KICK)));
}

// The line under what voice is doing: whose it is, as a row of the spaces list,
// dimmer: an icon, the space kept whole where it can be, and the title in what
// is left.
function who(t, pic, name, more) {
  return h_flex()
    .min_w(0)
    .gap(5)
    .items_center()
    .text_size(11.5)
    .line_height("14px")
    .when(Boolean(pic), (el) => el.child(pic))
    .child(div().flex_none().max_w(more ? 84 : 140).truncate().text_color(t.muted).child(name))
    .when(Boolean(more), (el) => el.child(div().flex_1().min_w(0).truncate().text_color(t.dim).child(more)));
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
    // Who is heard: { you, waiting } while you dictate, waiting where an agent's
    // speech is held until you end, { address } of an agent Herdr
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
    // The agents Herdr knows how to draw, for one it doesn't show.
    this.known = [];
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
    cx.spawn(async () => {
      try {
        this.known = await knownAgents();
      } catch {}
    });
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
    const next = v?.dictating === true ? { you: true, waiting: v.speaking === true } : v?.speaker ? await this.place(v.speaker) : null;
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

  // How Herdr draws the agent voice names `name`, as claude or claude-code,
  // where it knows one.
  program(name) {
    return this.known.find((p) => name === p.run?.[0] || name === p.key || name.startsWith(`${p.key}-`)) ?? null;
  }

  render(cx) {
    if (this.launcher) return div();
    const t = theme();
    const s = this.shown;
    const a = s?.address ? agents().find((x) => x.address === s.address) : null;
    const box = h_flex()
      .id("voice-speaking")
      .w(180)
      .h(44)
      .px(10)
      .gap(8)
      .items_center()
      .bg(t.chrome)
      .border(1)
      .border_color(t.border)
      .rounded(8);
    // Two lines either way: what voice is doing, and under it whose it is.
    const lines = (doing, under) => v_flex()
      .flex_1()
      .min_w(0)
      .gap(1)
      .child(div().truncate().text_size(13).line_height("16px").text_color(t.foreground).child(doing))
      .when(Boolean(under), (el) => el.child(under));
    if (s?.you) {
      // The agent in front, while Herdr is: the one the words are typed to.
      const to = app().active ? agents().find((x) => x.focused) : null;
      const under = s.waiting
        ? div().truncate().text_size(11.5).line_height("14px").text_color(t.muted).child("Speech waiting")
        : to ? who(t, icon(to.program, 12, t.muted), ...label(to)) : null;
      return box.child(lines("Dictating", under)).child(mark(t.ansi1, true));
    }
    if (!a && !s?.name) return box.justify_center().child(mark(t.dim, false));
    const pic = icon(a ? a.program : this.program(s.name), 12, t.muted);
    const [name, more] = a ? label(a) : [s.name, s.project];
    const under = who(t, pic, name, more)
      .id("voice-speaking-agent")
      // Pressed, the agent is a button, not a handle to drag the box by.
      .when(Boolean(a), (el) => el
        .cursor_pointer()
        .on_mouse_down("left", (_e, cx) => cx.stop_propagation())
        .on_click(() => run("pane.focus", { pane: a.pane })));
    return box.child(lines("Speaking", under)).child(mark(t.accent, true));
  }
}
