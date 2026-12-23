import { Component } from '@angular/core';

import { Build } from './build/build';
import { Databases } from './databases/databases';
import { Download } from './download/download';
import { Features } from './features/features';
import { Footer } from './footer/footer';
import { Header } from './header/header';
import { Hero } from './hero/hero';
import { Shortcuts } from './shortcuts/shortcuts';

@Component({
  selector: 'app-root',
  imports: [Header, Hero, Shortcuts, Features, Databases, Download, Build, Footer],
  template: `
    <a class="skip" href="#main">Skip to content</a>
    <app-header />
    <main id="main">
      <app-hero />
      <app-shortcuts />
      <app-features />
      <app-databases />
      <app-download />
      <app-build />
    </main>
    <app-footer />
  `,
})
export class App {}
