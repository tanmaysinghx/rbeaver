import { Component, signal } from '@angular/core';
import { REPO } from '../links';

@Component({
  selector: 'app-hero',
  templateUrl: './hero.html',
  styleUrl: './hero.css',
})
export class Hero {
  protected readonly repo = REPO;
  /** How much of the Light screenshot shows, in percent. */
  protected readonly split = signal(56);

  protected move(event: Event) {
    this.split.set((event.target as HTMLInputElement).valueAsNumber);
  }
}
