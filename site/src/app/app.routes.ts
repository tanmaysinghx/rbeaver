import { Routes } from '@angular/router';
import { GROUPS, LOAD } from './generated/guide';
import { Home } from './home/home';

export const routes: Routes = [
  { path: '', component: Home },
  ...GROUPS.flatMap((g) => g.pages).map((page) => ({
    path: page.slug ? `docs/${page.slug}` : 'docs',
    loadComponent: () => import('./docs/docs').then((m) => m.Docs),
    data: { page },
    resolve: { content: () => LOAD[page.slug]().then((m) => m.default) },
  })),
];
