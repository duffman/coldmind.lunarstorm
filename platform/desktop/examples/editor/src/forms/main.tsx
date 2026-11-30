import { View, Label, Memo, Edit, Panel, outlet, action, type CloseQuery } from '@desktop/forms';
import { native } from '@desktop/api';
import { readText, writeText } from 'lunar:hostapi/fs';

/** How many files File › Open Recent lists (the menu has this many fixed items). */
const RECENT = 5;

/** What the editor keeps between runs, in `<app name>.settings.json` under the first `fs` root. */
interface Settings {
  /** Window width in logical pixels. */
  width?: number;
  /** Window height in logical pixels. */
  height?: number;
  /** View › Word Wrap. */
  wordWrap?: boolean;
  /** Recently opened or saved files, newest first. */
  recent?: string[];
}

/**
 * The editor window: one text file at a time, with New, Open, Open Recent, Save and
 * Save As, the Edit menu's undo/redo/clipboard roles, a find and replace bar, word
 * wrap, a title and status bar that show the file and whether it is modified, files
 * dropped on the window, and a guard against closing with unsaved changes.
 */
export class Main extends View {
  /** The document. */
  @outlet doc!: Memo;
  /** File, size and modified state. */
  @outlet status!: Label;
  /** The find and replace bar (Edit › Find…). */
  @outlet findBar!: Panel;
  /** What to find. */
  @outlet findText!: Edit;
  /** What to replace it with. */
  @outlet replaceText!: Edit;
  /** The find bar's result. */
  @outlet findResult!: Label;

  /** The open file's path; `null` for an untitled document. */
  #path: string | null = null;
  /** The text as last opened or saved: the document is modified when it differs. */
  #saved = '';
  /** The settings as last read or written. */
  #settings: Settings = {};

  /** Whether the document differs from the file. */
  get #dirty(): boolean {
    return this.doc.text !== this.#saved;
  }

  /** The settings file's name, relative to the first `fs` root. */
  async #settingsFile(): Promise<string> {
    return `${await native.app.name()}.settings.json`;
  }

  /** Writes the settings; a failure shows in the status bar. */
  async #saveSettings(): Promise<void> {
    try {
      await writeText(await this.#settingsFile(), JSON.stringify(this.#settings, null, 2));
    } catch (error) {
      this.status.caption = `settings not saved: ${code(error)}`;
    }
  }

  /** Shows the file name and modified state in the title and the status bar. */
  #refresh(): void {
    const name = this.#path === null ? 'Untitled' : basename(this.#path);
    void native.window.setTitle('Main', `${this.#dirty ? '• ' : ''}${name} — Editor`);
    const text = this.doc.text;
    // A final newline ends the last line; it does not start another one.
    const lines = text === '' ? 0 : text.split('\n').length - (text.endsWith('\n') ? 1 : 0);
    this.status.caption = `${this.#path ?? 'Untitled'} · ${lines} lines · ${text.length} characters${this.#dirty ? ' · modified' : ''}`;
  }

  /** Puts `path` first in Open Recent and shows the list in the menu. */
  async #remember(path: string): Promise<void> {
    this.#settings.recent = [path, ...(this.#settings.recent ?? []).filter((p) => p !== path)].slice(0, RECENT);
    this.#showRecent();
    await this.#saveSettings();
  }

  /** Shows the recent files in the fixed Open Recent items; unused items read "—" and are disabled. */
  #showRecent(): void {
    const recent = this.#settings.recent ?? [];
    for (let i = 0; i < RECENT; i += 1) {
      void native.menu.setCaption('Main', `recent${i}`, recent[i] ?? '—');
      void native.menu.setEnabled('Main', `recent${i}`, recent[i] !== undefined);
    }
  }

  /**
   * Loads a file into the document.
   * @param path absolute, under one of the app's `fs` roots
   */
  async #load(path: string): Promise<void> {
    try {
      const text = await readText(path);
      this.doc.text = text;
      this.#saved = text;
      this.#path = path;
      await this.#remember(path);
    } catch (error) {
      // The host reads only under the app's `fs` roots (EACCES elsewhere).
      await native.dialog.message({ level: 'error', title: 'Not opened', text: `${path}: ${code(error)}`, form: 'Main' });
    }
    this.#refresh();
  }

  /**
   * Writes the document to `path`.
   * @param path absolute, under one of the app's `fs` roots
   * @return whether it was written
   */
  async #write(path: string): Promise<boolean> {
    const text = this.doc.text;
    try {
      await writeText(path, text);
    } catch (error) {
      await native.dialog.message({ level: 'error', title: 'Not saved', text: `${path}: ${code(error)}`, form: 'Main' });
      return false;
    }
    this.#saved = text;
    this.#path = path;
    await this.#remember(path);
    this.#refresh();
    return true;
  }

  /**
   * Saves to the open file, or asks for one.
   * @return whether the document was saved
   */
  async #save(): Promise<boolean> {
    return this.#path === null ? this.#saveAs() : this.#write(this.#path);
  }

  /**
   * Asks for a file and saves to it.
   * @return whether the document was saved
   */
  async #saveAs(): Promise<boolean> {
    const path: string | null = await native.dialog.saveFile({
      title: 'Save as',
      defaultName: this.#path === null ? 'Untitled.txt' : basename(this.#path),
      filters: [{ name: 'Text', extensions: ['txt', 'md'] }],
      form: 'Main',
    });
    return path === null ? false : this.#write(path);
  }

  /**
   * Asks whether unsaved changes may be dropped, saving them on "yes".
   * @param doing what is about to happen ("closing", "opening another file")
   * @return whether to go on
   */
  async #mayDiscard(doing: string): Promise<boolean> {
    if (!this.#dirty) return true;
    const answer: string = await native.dialog.message({
      level: 'warning',
      buttons: 'yesNo',
      title: 'Unsaved changes',
      text: `Save the changes to ${this.#path === null ? 'Untitled' : basename(this.#path)} before ${doing}?`,
      form: 'Main',
    });
    return answer === 'yes' ? this.#save() : true;
  }

  /** File › New. */
  @action async newClick(): Promise<void> {
    if (!(await this.#mayDiscard('starting a new document'))) return;
    this.doc.text = '';
    this.#saved = '';
    this.#path = null;
    this.#refresh();
  }

  /** File › Open…. */
  @action async openClick(): Promise<void> {
    if (!(await this.#mayDiscard('opening another file'))) return;
    const path: string | null = await native.dialog.openFile({ title: 'Open', filters: [{ name: 'Text', extensions: ['txt', 'md'] }], form: 'Main' });
    if (path !== null) await this.#load(path);
  }

  /**
   * File › Open Recent › one of the fixed items.
   * @param index the item's place in the list
   */
  async #openRecent(index: number): Promise<void> {
    const path = this.#settings.recent?.[index];
    if (path === undefined || !(await this.#mayDiscard('opening another file'))) return;
    await this.#load(path);
  }

  /** File › Open Recent › first. */
  @action recent0Click(): Promise<void> {
    return this.#openRecent(0);
  }

  /** File › Open Recent › second. */
  @action recent1Click(): Promise<void> {
    return this.#openRecent(1);
  }

  /** File › Open Recent › third. */
  @action recent2Click(): Promise<void> {
    return this.#openRecent(2);
  }

  /** File › Open Recent › fourth. */
  @action recent3Click(): Promise<void> {
    return this.#openRecent(3);
  }

  /** File › Open Recent › fifth. */
  @action recent4Click(): Promise<void> {
    return this.#openRecent(4);
  }

  /** File › Save. */
  @action async saveClick(): Promise<void> {
    await this.#save();
  }

  /** File › Save As…. */
  @action async saveAsClick(): Promise<void> {
    await this.#saveAs();
  }

  /** Every edit: the title and status bar follow the modified state. */
  @action docChange(): void {
    this.#refresh();
  }

  /** Edit › Find…: shows the find bar. */
  @action findClick(): void {
    this.findBar.visible = true;
  }

  /** The find bar's Close. */
  @action findCloseClick(): void {
    this.findBar.visible = false;
  }

  /** The find bar's Find: counts the matches and names the first one's line. */
  @action findNextClick(): void {
    const needle = this.findText.text;
    if (needle === '') {
      this.findResult.caption = '';
      return;
    }
    const text = this.doc.text;
    const first = text.indexOf(needle);
    const count = first < 0 ? 0 : text.split(needle).length - 1;
    this.findResult.caption = first < 0 ? 'not found' : `${count} found, first on line ${text.slice(0, first).split('\n').length}`;
  }

  /** The find bar's Replace All. */
  @action replaceAllClick(): void {
    const needle = this.findText.text;
    if (needle === '') return;
    const parts = this.doc.text.split(needle);
    this.doc.text = parts.join(this.replaceText.text);
    this.findResult.caption = `${parts.length - 1} replaced`;
    this.#refresh();
  }

  /** View › Word Wrap. */
  @action async wordWrapClick(): Promise<void> {
    this.#settings.wordWrap = !this.doc.wordWrap;
    this.doc.wordWrap = this.#settings.wordWrap;
    await native.menu.setChecked('Main', 'wordWrap', this.#settings.wordWrap);
    await this.#saveSettings();
  }

  /** Help › About. */
  @action aboutClick(): void {
    void native.window.open('About');
  }

  /**
   * A file dropped on the window opens in place of the document.
   * @param args the dropped paths
   */
  @action async formDropFiles(args: { files: string[] }): Promise<void> {
    const [path] = args.files;
    if (path !== undefined && (await this.#mayDiscard('opening another file'))) await this.#load(path);
  }

  /** On start: settings (window size, word wrap, recent files), then an untitled document. */
  @action async formCreate(): Promise<void> {
    try {
      this.#settings = JSON.parse(await readText(await this.#settingsFile())) as Settings;
    } catch {
      // First run: no settings yet.
    }
    const { width, height, wordWrap } = this.#settings;
    if (width !== undefined && height !== undefined) await native.window.setSize('Main', width, height);
    if (wordWrap !== undefined) {
      this.doc.wordWrap = wordWrap;
      await native.menu.setChecked('Main', 'wordWrap', wordWrap);
    }
    this.#showRecent();
    this.#refresh();
  }

  /**
   * Before closing: unsaved changes are saved or dropped; a cancelled save keeps the window open.
   * @param query set `cancel` to keep the window open
   */
  @action async formCloseQuery(query: CloseQuery): Promise<void> {
    if (!(await this.#mayDiscard('closing'))) query.cancel = true;
  }

  /** On close: the window size for the next run. */
  @action async formClose(): Promise<void> {
    const { width, height } = (await native.window.bounds('Main')) as { width: number; height: number };
    this.#settings.width = width;
    this.#settings.height = height;
    await this.#saveSettings();
  }

  /** The layout: the frontend. Every prop the code writes is set here, so the form class has it. */
  content() {
    return (
      <form
        name="Main"
        caption="Editor"
        width={900}
        height={640}
        menu="mainMenu"
        onCreate={this.formCreate}
        onCloseQuery={this.formCloseQuery}
        onClose={this.formClose}
        onDropFiles={this.formDropFiles}
      >
        <mainmenu name="mainMenu">
          <menuitem name="fileMenu" caption="File">
            <menuitem name="new" caption="New" shortcut="CmdOrCtrl+N" onClick={this.newClick} />
            <menuitem name="open" caption="Open…" shortcut="CmdOrCtrl+O" onClick={this.openClick} />
            <menuitem name="recentMenu" caption="Open Recent">
              <menuitem name="recent0" caption="—" enabled={false} onClick={this.recent0Click} />
              <menuitem name="recent1" caption="—" enabled={false} onClick={this.recent1Click} />
              <menuitem name="recent2" caption="—" enabled={false} onClick={this.recent2Click} />
              <menuitem name="recent3" caption="—" enabled={false} onClick={this.recent3Click} />
              <menuitem name="recent4" caption="—" enabled={false} onClick={this.recent4Click} />
            </menuitem>
            <menuitem name="save" caption="Save" shortcut="CmdOrCtrl+S" onClick={this.saveClick} />
            <menuitem name="saveAs" caption="Save As…" shortcut="CmdOrCtrl+Shift+S" onClick={this.saveAsClick} />
            <menuitem name="quit" caption="Quit" role="quit" />
          </menuitem>
          <menuitem name="editMenu" caption="Edit">
            <menuitem name="undo" caption="Undo" role="undo" />
            <menuitem name="redo" caption="Redo" role="redo" />
            <menuitem name="cut" caption="Cut" role="cut" />
            <menuitem name="copy" caption="Copy" role="copy" />
            <menuitem name="paste" caption="Paste" role="paste" />
            <menuitem name="selectAll" caption="Select All" role="selectAll" />
            <menuitem name="find" caption="Find…" shortcut="CmdOrCtrl+F" onClick={this.findClick} />
          </menuitem>
          <menuitem name="viewMenu" caption="View">
            <menuitem name="wordWrap" caption="Word Wrap" checked={true} onClick={this.wordWrapClick} />
          </menuitem>
          <menuitem name="helpMenu" caption="Help">
            <menuitem name="about" caption="About Editor" onClick={this.aboutClick} />
          </menuitem>
        </mainmenu>
        <panel name="findBar" align="top" layout="row" gap={8} padding={6} visible={false}>
          <edit name="findText" text="" placeholder="Find" />
          <edit name="replaceText" text="" placeholder="Replace with" />
          <button name="findNext" caption="Find" onClick={this.findNextClick} />
          <button name="replaceAll" caption="Replace All" onClick={this.replaceAllClick} />
          <label name="findResult" caption="" />
          <button name="findClose" caption="Close" onClick={this.findCloseClick} />
        </panel>
        <memo name="doc" align="client" text="" placeholder="Type, or open a file (⌘O)" wordWrap={true} onChange={this.docChange} />
        <label name="status" align="bottom" caption="Untitled" />
      </form>
    );
  }
}

/**
 * The last part of a path.
 * @param path a file path
 * @return its file name
 */
function basename(path: string): string {
  return path.slice(path.lastIndexOf('/') + 1);
}

/**
 * The error code of a failed host call, or the error itself.
 * @param error what was thrown
 * @return a short description
 */
function code(error: unknown): string {
  return String((error as { code?: string }).code ?? error);
}
