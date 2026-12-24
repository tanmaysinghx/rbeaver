import { Component, ElementRef, signal, viewChild } from '@angular/core';
import { RouterLink } from '@angular/router';
import { RELEASE } from '../generated/release';
import { REPO } from '../links';

@Component({
  selector: 'app-build',
  imports: [RouterLink],
  templateUrl: './build.html',
  styleUrl: './build.css',
})
export class Build {
  protected readonly released = !!RELEASE;
  protected readonly commands = `git clone ${REPO}\ncd rbeaver\ncargo run --release -p rbeaver-app -- --demo`;
  protected readonly copied = signal(false);
  private readonly code = viewChild.required<ElementRef<HTMLElement>>('code');

  protected async copy() {
    try {
      await navigator.clipboard.writeText(this.commands);
      this.copied.set(true);
      setTimeout(() => this.copied.set(false), 2000);
    } catch {
      // no clipboard access: select the text so Ctrl+C works
      getSelection()?.selectAllChildren(this.code().nativeElement);
    }
  }
}
