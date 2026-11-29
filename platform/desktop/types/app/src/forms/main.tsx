import { View, Label, Memo, outlet, action } from '@desktop/forms';
import { native } from '@desktop/api';
import { readText, writeText } from 'lunarstorm:hostapi/fs';

/**
 * Where the window size is kept: `<app name>.settings.json` in the app's first `fs` root
 * (`~/Documents`, lunar.project.json). A root that does not exist is dropped by the host,
 * so the starter's root is one every desktop has.
 */
const settings = async (): Promise<string> => `${await native.app.name()}.settings.json`;

/**
 * The main window: a greeting the backend rewrites each time Greet is clicked, a
 * File menu that opens a text file into the memo, Help › About, and a window size
 * kept between runs.
 */
export class Main extends View {
  /** The greeting label: the backend reads and writes its props. */
  @outlet greeting!: Label;
  /** The opened file's text. */
  @outlet note!: Memo;
  /** What the last file or settings operation did. */
  @outlet status!: Label;

  /** Backend state: it never crosses to the frontend. */
  #count = 0;

  /** Called by the UI when Greet is clicked; runs on the backend. */
  @action greetClick(): void {
    this.#count += 1;
    this.greeting.caption = `Hello ×${this.#count}`;
  }

  /** File › Open…: picks a text file and shows it in the memo. */
  @action async openClick(): Promise<void> {
    const path: string | null = await native.dialog.openFile({ title: 'Open a text file', filters: [{ name: 'Text', extensions: ['txt', 'md'] }], form: 'Main' });
    if (path === null) return;
    try {
      this.note.text = await readText(path);
      this.status.caption = path;
    } catch (error) {
      // The host reads only under the app's `fs` roots (EACCES elsewhere).
      this.status.caption = `not opened: ${(error as { code?: string }).code ?? error}`;
    }
  }

  /** Help › About: opens the About form. */
  @action aboutClick(): void {
    void native.window.open('About');
  }

  /** On start: restores the saved window size, if there is one. */
  @action async formCreate(): Promise<void> {
    try {
      const { width, height } = JSON.parse(await readText(await settings())) as { width: number; height: number };
      await native.window.setSize('Main', width, height);
    } catch {
      // First run, or no settings yet: the layout's size stands.
    }
  }

  /** On close: saves the window size for the next run. */
  @action async formClose(): Promise<void> {
    const { width, height } = (await native.window.bounds('Main')) as { width: number; height: number };
    try {
      await writeText(await settings(), JSON.stringify({ width, height }));
    } catch (error) {
      this.status.caption = `settings not saved: ${(error as { code?: string }).code ?? error}`;
    }
  }

  /** The layout: the frontend. */
  content() {
    return (
      <form name="Main" caption="Lunarstorm" menu="mainMenu" onCreate={this.formCreate} onClose={this.formClose}>
        <mainmenu name="mainMenu">
          <menuitem name="fileMenu" caption="File">
            <menuitem name="open" caption="Open…" shortcut="CmdOrCtrl+O" onClick={this.openClick} />
            <menuitem name="quit" caption="Quit" role="quit" />
          </menuitem>
          <menuitem name="helpMenu" caption="Help">
            <menuitem name="about" caption="About" onClick={this.aboutClick} />
          </menuitem>
        </mainmenu>
        <panel name="top" align="top" layout="row" gap={8}>
          <label name="greeting" caption="Hello" />
          <button name="greet" caption="Greet" onClick={this.greetClick} />
        </panel>
        <memo name="note" align="client" readOnly={true} />
        <label name="status" align="bottom" caption="" />
      </form>
    );
  }
}
