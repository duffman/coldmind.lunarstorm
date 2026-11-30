import { View, action } from '@desktop/forms';
import { native } from '@desktop/api';

/** The About window: opened from Help › About Editor, closed by its button. */
export class About extends View {
  /** Closes this window. */
  @action closeClick(): void {
    void native.window.close('About');
  }

  /** The layout: the frontend. */
  content() {
    return (
      <form name="About" caption="About Editor" width={320} height={160} owner="Main" visible={false}>
        <label name="title" align="top" caption="Editor — a LunarStorm desktop app" />
        <button name="close" align="bottom" caption="Close" onClick={this.closeClick} />
      </form>
    );
  }
}
