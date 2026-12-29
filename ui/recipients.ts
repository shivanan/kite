import { count, el } from "./parts";
import { addressOf, isComplete, nameOf, splitPeople } from "./people";

interface Pill {
  person: string;
  element: HTMLElement;
}

/** Each line of people by its row, so a pill can be dropped anywhere on it. */
const rows = new Map<Element, Recipients>();

/** To, Cc or Bcc: a pill for each person, and a place to type the next one. */
export class Recipients {
  private pills: Pill[] = [];
  private selected = new Set<Pill>();
  /** Where a Shift selection starts, and where it has got to. */
  private anchor = 0;
  private at = 0;
  private readonly box: HTMLElement;

  /** `before` and `after` are called around every change you make to the pills. */
  constructor(readonly input: HTMLInputElement, private readonly before: () => void, private readonly after: () => void) {
    this.box = input.parentElement!;
    rows.set(this.box.parentElement!, this);
    input.addEventListener("input", (e) => !(e as InputEvent).isComposing && this.typed());
    input.addEventListener("paste", (e) => this.paste(e));
    // Half a name stays text: you may only have looked at another window.
    input.addEventListener("blur", () => document.hasFocus() && isComplete(input.value) && this.finish());
    // On the box, so the list of suggestions gets each key first.
    this.box.addEventListener("keydown", (e) => (e.target === input ? this.inputKey(e) : this.pillKey(e)));
    this.box.addEventListener("pointerdown", (e) => this.press(e));
    this.box.addEventListener("mousedown", (e) => {
      if (e.target === input) return;
      e.preventDefault();
      if (e.target === this.box) input.focus();
    });
    this.box.addEventListener("click", (e) => {
      const pill = (e.target as Element).closest("button") && this.pillOf(e.target);
      if (pill) this.remove([pill.person]);
    });
    this.box.addEventListener("dblclick", (e) => {
      const pill = this.pillOf(e.target);
      if (pill) this.edit(pill);
    });
    // Choosing something from a menu leaves the selection alone.
    document.addEventListener("focusin", ({ target }) => {
      if (target instanceof Element && !this.box.contains(target) && !target.closest("dialog")) this.select([]);
    });
  }

  /** Everyone, including whoever is still being typed. */
  get people() {
    return [...this.pills.map((p) => p.person), ...splitPeople(this.input.value)];
  }

  get value() {
    return this.people.join(", ");
  }

  set value(line: string) {
    this.input.value = "";
    this.draw(splitPeople(line));
  }

  get chosen() {
    return this.pills.filter((p) => this.selected.has(p)).map((p) => p.person);
  }

  focus() {
    this.input.focus();
  }

  /** Nobody is added twice. */
  add(people: string[]) {
    this.before();
    this.put(people);
    this.after();
  }

  remove(people: string[]) {
    this.before();
    this.drop(people);
    this.after();
  }

  moveTo(other: Recipients) {
    const people = this.chosen;
    if (other === this || !people.length) return;
    this.before();
    this.drop(people);
    other.put(people);
    const moved = other.pills.filter((p) => people.some((q) => addressOf(q) === addressOf(p.person)));
    other.anchor = other.pills.indexOf(moved[0]);
    other.at = other.pills.indexOf(moved.at(-1)!);
    moved.at(-1)!.element.focus();
    other.select(moved);
    this.after();
  }

  /** Replaces what is being typed with `person`. */
  complete(person: string) {
    this.input.value = "";
    this.add([person]);
  }

  private put(people: string[]) {
    const all = this.pills.map((p) => p.person);
    for (const person of people) if (!all.some((p) => addressOf(p) === addressOf(person))) all.push(person);
    this.draw(all);
  }

  private drop(people: string[]) {
    const focused = this.box.contains(document.activeElement);
    const next = this.pills.findIndex((p) => people.includes(p.person));
    this.draw(this.pills.map((p) => p.person).filter((p) => !people.includes(p)));
    const typing = splitPeople(this.input.value);
    if (typing.some((p) => people.includes(p))) this.input.value = typing.filter((p) => !people.includes(p)).join(", ");
    if (!focused) return;
    if (this.pills[next]) this.goTo(next);
    else this.focus();
  }

  private draw(people: string[]) {
    this.selected.clear();
    for (const { element } of this.pills) element.remove();
    this.pills = people.map((person) => {
      const cross = el("button", "", "×");
      cross.type = "button";
      cross.tabIndex = -1;
      cross.ariaLabel = `Remove ${nameOf(person)}`;
      const element = el("span", "k-person", el("span", "", nameOf(person)), cross);
      element.tabIndex = -1;
      element.title = isComplete(person) ? person : `"${person}" isn't an email address`;
      element.role = "button";
      element.ariaPressed = "false";
      element.classList.toggle("is-wrong", !isComplete(person));
      return { person, element };
    });
    this.input.before(...this.pills.map((p) => p.element));
  }

  // Typing

  private finish() {
    const people = splitPeople(this.input.value);
    this.input.value = "";
    if (people.length) this.add(people);
  }

  /** A comma ends a person, and so does a space after a complete address. */
  private typed() {
    const { value } = this.input;
    const people = splitPeople(value);
    const ended = splitPeople(`${value}x`).at(-1) === "x" && /[,;]\s*$/.test(value);
    if (ended || (/\s$/.test(value) && isComplete(value))) return this.finish();
    if (people.length < 2) return;
    this.input.value = people.pop()!;
    this.add(people);
  }

  private paste(e: ClipboardEvent) {
    const text = e.clipboardData?.getData("text/plain") ?? "";
    if (this.input.value || !(/[,;\n]/.test(text.trim()) || isComplete(text))) return;
    e.preventDefault();
    this.add(splitPeople(text));
  }

  private inputKey(e: KeyboardEvent) {
    if (e.isComposing) return;
    const { input } = this;
    const atStart = input.selectionStart === 0 && input.selectionEnd === 0;
    if (e.key === "Enter" && !e.metaKey) {
      // It must not send the email.
      e.preventDefault();
      if (isComplete(input.value)) this.finish();
    } else if (atStart && this.pills.length && (e.key === "Backspace" || (e.key === "ArrowLeft" && !e.metaKey))) {
      this.use(e);
      this.goTo(this.pills.length - 1);
    } else if (e.key === "a" && e.metaKey && !input.value && this.pills.length) {
      this.use(e);
      this.selectAll();
    }
  }

  // Selecting

  private use(e: Event) {
    e.preventDefault();
    e.stopPropagation();
  }

  private pillOf(target: EventTarget | null) {
    return this.pills.find((p) => target instanceof Node && p.element.contains(target));
  }

  private select(pills: Pill[]) {
    this.selected = new Set(pills);
    for (const pill of this.pills) pill.element.ariaPressed = String(this.selected.has(pill));
  }

  private selectAll() {
    this.anchor = 0;
    this.goTo(this.pills.length - 1, true);
  }

  /** Selects one pill, or with `stretch` everyone from the last one you chose. */
  private goTo(index: number, stretch = false) {
    this.at = index;
    if (!stretch) this.anchor = index;
    this.pills[index].element.focus();
    this.select(this.pills.slice(Math.min(this.anchor, index), Math.max(this.anchor, index) + 1));
  }

  private pillKey(e: KeyboardEvent) {
    const pill = this.pillOf(e.target);
    if (!pill || e.isComposing) return;
    const step = { ArrowLeft: -1, ArrowRight: 1 }[e.key];
    if (e.metaKey) {
      if (e.key === "a") this.selectAll();
      else if (e.key === "c" || e.key === "x") {
        void navigator.clipboard.writeText(this.chosen.join(", "));
        if (e.key === "x") this.remove(this.chosen);
      } else return;
    } else if (step) {
      const next = this.at + step;
      if (next < this.pills.length) this.goTo(Math.max(0, next), e.shiftKey);
      else if (!e.shiftKey) this.focus(), this.select([]);
    } else if (e.key === "Backspace" || e.key === "Delete") this.remove(this.chosen);
    else if (e.key === "Enter") this.edit(pill);
    else if (e.key === "Escape") this.focus(), this.select([]);
    else {
      // Letters are typed in the field.
      if (e.key.length === 1) this.focus(), this.select([]);
      return;
    }
    this.use(e);
  }

  /** Turns a pill back into text. */
  private edit({ person }: Pill) {
    this.finish();
    this.remove([person]);
    this.focus();
    this.input.value = person;
    this.input.select();
  }

  // The mouse. The browser's own dragging is left alone, as Tauri may catch it for files.

  private press(e: PointerEvent) {
    const pill = this.pillOf(e.target);
    if (!pill || e.button || (e.target as Element).closest("button")) return;
    const index = this.pills.indexOf(pill);
    const wasSelected = this.selected.has(pill);
    if (e.shiftKey && this.selected.size) this.goTo(index, true);
    else if (e.metaKey) {
      const pills = this.pills.filter((p) => this.selected.has(p) !== (p === pill));
      this.anchor = this.at = index;
      pill.element.focus();
      this.select(pills);
    } else if (wasSelected) pill.element.focus();
    else this.goTo(index);
    if (this.selected.has(pill)) this.drag(e, () => wasSelected && !e.shiftKey && !e.metaKey && this.goTo(index));
  }

  /** `clicked` runs if the mouse never moved. */
  private drag(start: PointerEvent, clicked: () => void) {
    const people = this.chosen;
    let ghost: HTMLElement | null = null;
    const over = (e: PointerEvent) => {
      const row = document.elementFromPoint(e.clientX, e.clientY)?.closest(".field");
      return row ? rows.get(row) : undefined;
    };
    const mark = (to?: Recipients) => rows.forEach((field, row) => row.classList.toggle("is-target", field === to && field !== this));
    const listening = new AbortController();
    const on = { signal: listening.signal, capture: true };
    const stop = () => {
      listening.abort();
      ghost?.remove();
      mark();
      this.box.classList.remove("is-dragging");
    };
    window.addEventListener("pointermove", (e) => {
      if (!ghost) {
        if (Math.hypot(e.clientX - start.clientX, e.clientY - start.clientY) < 4) return;
        ghost = el("div", "k-person k-ghost", people.length > 1 ? count(people.length, "person", "people") : nameOf(people[0]));
        document.body.append(ghost);
        this.box.classList.add("is-dragging");
      }
      ghost.style.translate = `${e.clientX + 8}px ${e.clientY + 8}px`;
      mark(over(e));
    }, on);
    window.addEventListener("pointerup", (e) => {
      const moved = !!ghost;
      stop();
      const to = over(e);
      if (!moved) clicked();
      else if (to) this.moveTo(to);
    }, on);
    window.addEventListener("pointercancel", stop, on);
    // Fields inside the page say this too.
    window.addEventListener("blur", (e) => e.target === window && stop(), on);
    window.addEventListener("keydown", (e) => {
      if (e.key !== "Escape") return;
      this.use(e);
      stop();
    }, on);
  }
}
