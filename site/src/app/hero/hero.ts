import { Component, signal } from '@angular/core';
import { RouterLink } from '@angular/router';
import { RELEASE, RELEASE_MACOS } from '../generated/release';

@Component({
  selector: 'app-hero',
  imports: [RouterLink],
  templateUrl: './hero.html',
  styleUrl: './hero.css',
})
export class Hero {
  protected readonly version = RELEASE.replace(/^v/, '');
  protected readonly macos = RELEASE_MACOS;
  /** How much of the Light screenshot shows, in percent. */
  protected readonly split = signal(56);

  protected move(event: Event) {
    this.split.set((event.target as HTMLInputElement).valueAsNumber);
  }
}
