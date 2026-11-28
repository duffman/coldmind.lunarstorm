import { View, Label, outlet, action } from '@desktop/forms';

/** The main window: a greeting the backend rewrites each time Greet is clicked. */
export class Main extends View {
  /** The greeting label: the backend reads and writes its props. */
  @outlet greeting!: Label;

  /** Backend state: it never crosses to the frontend. */
  #count = 0;

  /** Called by the UI when Greet is clicked; runs on the backend. */
  @action greetClick(): void {
    this.#count += 1;
    this.greeting.caption = `Hello ×${this.#count}`;
  }

  /** The layout: the frontend. */
  content() {
    return (
      <form name="Main" caption="Lunarstorm">
        <panel name="top" align="top" layout="row" gap={8}>
          <label name="greeting" caption="Hello" />
          <button name="greet" caption="Greet" onClick={this.greetClick} />
        </panel>
      </form>
    );
  }
}
