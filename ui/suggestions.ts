import { el } from "./parts";

const box = document.getElementById("suggestions")!;

/** The list of people under what you're typing. Only one is ever open. */
export class Suggestions {
  private people: string[] = [];
  private at = 0;
  /** What the list was made for. */
  private made = "";

  /** `typed` is what you're typing now, or `null` if it isn't a person. */
  constructor(private readonly input: HTMLElement, private readonly typed: () => string | null, private readonly choose: (person: string) => void) {
    input.addEventListener("keydown", (e) => this.key(e));
    input.addEventListener("blur", () => this.hide());
    input.addEventListener("scroll", () => this.hide());
  }

  hide() {
    if (!this.people.length) return;
    this.people = [];
    box.hidden = true;
  }

  /** `hint` says something about a person, such as that they are already on the email. */
  show(people: string[], under: DOMRect, hint = (_: string) => "") {
    this.hide();
    if (!people.length) return;
    this.people = people;
    this.at = 0;
    this.made = this.typed() ?? "";
    box.replaceChildren(...people.map((person) => {
      const li = el("li", "", el("span", "", person), el("span", "k-pal-hint", hint(person)));
      li.role = "option";
      // Before the click takes focus away and hides the list.
      li.onmousedown = (e) => {
        e.preventDefault();
        this.take(person);
      };
      return li;
    }));
    box.hidden = false;
    const below = under.bottom + box.offsetHeight < innerHeight;
    box.style.top = `${below ? under.bottom : Math.max(0, under.top - box.offsetHeight)}px`;
    box.style.left = `${Math.max(0, Math.min(under.left, innerWidth - box.offsetWidth - 8))}px`;
    this.mark();
  }

  private mark() {
    [...box.children].forEach((li, i) => (li.ariaSelected = String(i === this.at)));
  }

  private take(person: string) {
    this.hide();
    this.choose(person);
  }

  private key(e: KeyboardEvent) {
    if (!this.people.length || e.metaKey || e.ctrlKey || e.isComposing) return;
    if (e.key === "ArrowDown") this.at = Math.min(this.people.length - 1, this.at + 1);
    else if (e.key === "ArrowUp") this.at = Math.max(0, this.at - 1);
    else if (e.key === "Enter" || (e.key === "Tab" && !e.shiftKey)) {
      // Typed faster than the list could follow: never pick someone you haven't been shown.
      if (this.typed() !== this.made) return this.hide();
      this.take(this.people[this.at]);
    } else if (e.key === "Escape") {
      this.hide();
      this.input.dispatchEvent(new Event("dismissed"));
    } else return;
    e.preventDefault();
    e.stopPropagation();
    this.mark();
  }
}
