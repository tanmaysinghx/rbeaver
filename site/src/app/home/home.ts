import { Component } from '@angular/core';

import { Build } from '../build/build';
import { Databases } from '../databases/databases';
import { Download } from '../download/download';
import { Features } from '../features/features';
import { Hero } from '../hero/hero';
import { Questions } from '../questions/questions';
import { describePage } from '../seo';
import { Shortcuts } from '../shortcuts/shortcuts';

@Component({
  selector: 'app-home',
  imports: [Hero, Shortcuts, Features, Databases, Download, Build, Questions],
  template: `
    <a class="skip" href="/#main">Skip to content</a>
    <main id="main">
      <app-hero />
      <app-shortcuts />
      <app-features />
      <app-databases />
      <app-download />
      <app-build />
      <app-questions />
    </main>
  `,
})
export class Home {
  constructor() {
    describePage(
      'RBeaver: the DBeaver you know, rebuilt in Rust',
      'RBeaver is a native database client in Rust with DBeaver Community’s layout, menus and shortcuts. Free, open source, pre-release.',
      '/',
    );
  }
}
