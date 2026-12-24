import { NgTemplateOutlet } from '@angular/common';
import { Component, ElementRef, ViewEncapsulation, computed, inject, input, signal, viewChild } from '@angular/core';
import { DomSanitizer } from '@angular/platform-browser';
import { Router, RouterLink } from '@angular/router';

import { GROUPS } from '../generated/guide';
import { REPO } from '../links';
import { describePage } from '../seo';
import { Entry, Hit, search } from './search';

interface Page {
  slug: string;
  title: string;
  description: string;
}

const PAGES: Page[] = GROUPS.flatMap((g) => g.pages);

/** One page of the guide. Its text comes from docs/guide, through tools/prepare.mjs. */
@Component({
  selector: 'app-docs',
  imports: [RouterLink, NgTemplateOutlet],
  templateUrl: './docs.html',
  styleUrl: './docs.css',
  // the text of the guide is plain HTML that Angular doesn't mark as this component's
  encapsulation: ViewEncapsulation.None,
  host: { '(document:keydown)': 'shortcut($event)' },
})
export class Docs {
  readonly page = input.required<Page>();
  readonly content = input.required<{ html: string; toc: { id: string; title: string }[] }>();

  protected readonly groups = GROUPS;
  private readonly sanitizer = inject(DomSanitizer);
  private readonly router = inject(Router);

  /** Our own Markdown, so it can be trusted; Angular would strip the ids of the headings. */
  protected readonly html = computed(() => this.sanitizer.bypassSecurityTrustHtml(this.content().html));
  private readonly index = computed(() => PAGES.findIndex((p) => p.slug === this.page().slug));
  protected readonly previous = computed<Page | undefined>(() => PAGES[this.index() - 1]);
  protected readonly next = computed<Page | undefined>(() => PAGES[this.index() + 1]);
  protected readonly source = computed(() => `${REPO}/blob/main/docs/guide/${this.page().slug || 'index'}.md`);
  protected readonly address = (slug: string) => (slug ? `/docs/${slug}` : '/docs');

  protected readonly query = signal('');
  private readonly entries = signal<Entry[]>([]);
  protected readonly failed = signal(false);
  protected readonly ready = computed(() => this.entries().length > 0);
  protected readonly hits = computed<Hit[]>(() => search(this.entries(), this.query()));
  private readonly box = viewChild.required<ElementRef<HTMLInputElement>>('box');

  constructor() {
    // inputs aren't set yet, the route's data is
    const { page } = this.route();
    describePage(`${page.title} · RBeaver docs`, page.description, page.slug ? `/docs/${page.slug}/` : '/docs/');
  }

  private route(): { page: Page } {
    let route = this.router.routerState.snapshot.root;
    while (route.firstChild) route = route.firstChild;
    return route.data as { page: Page };
  }

  /** The search text of all pages is fetched when somebody is about to search. */
  protected async load() {
    if (this.ready()) return;
    try {
      this.entries.set((await import('../generated/search')).default);
      this.failed.set(false);
    } catch {
      this.failed.set(true);
    }
  }

  protected type(event: Event) {
    this.query.set((event.target as HTMLInputElement).value);
    this.load();
  }

  protected openFirst(event: Event) {
    event.preventDefault();
    const [hit] = this.hits();
    if (hit) this.open(this.address(hit.slug), hit.id);
  }

  protected close() {
    this.query.set('');
  }

  protected shortcut(event: KeyboardEvent) {
    const typing = (event.target as HTMLElement | null)?.closest?.('input, textarea, select');
    if (event.key === '/' && !typing && !event.ctrlKey && !event.metaKey && !event.altKey) {
      event.preventDefault();
      this.box().nativeElement.focus();
    } else if (event.key === 'Escape' && this.query()) {
      this.close();
    }
  }

  private open(path: string, fragment: string) {
    this.close();
    this.router.navigate([path], { fragment: fragment || undefined });
  }

  /** Clicks in the text: links to other pages without a reload, and the Copy buttons. */
  protected async click(event: MouseEvent) {
    const target = event.target as HTMLElement;
    const button = target.closest<HTMLButtonElement>('button[data-copy]');
    if (button) {
      const code = button.parentElement!.querySelector('code')!;
      try {
        await navigator.clipboard.writeText(code.textContent ?? '');
        button.textContent = 'Copied';
        setTimeout(() => (button.textContent = 'Copy'), 2000);
      } catch {
        // no clipboard access: select the text so Ctrl+C works
        getSelection()?.selectAllChildren(code);
      }
      return;
    }
    const href = target.closest('a')?.getAttribute('href');
    if (href?.startsWith('/docs') && event.button === 0 && !event.ctrlKey && !event.metaKey && !event.shiftKey && !event.altKey) {
      event.preventDefault();
      const [path, fragment] = href.split('#');
      this.open(path, fragment);
    }
  }
}
