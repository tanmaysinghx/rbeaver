import { Component } from '@angular/core';
import { RouterLink } from '@angular/router';
import { REPO } from '../links';

@Component({
  selector: 'app-footer',
  imports: [RouterLink],
  templateUrl: './footer.html',
  styleUrl: './footer.css',
})
export class Footer {
  protected readonly links = [
    { label: 'Source', url: REPO },
    { label: 'Releases', url: REPO + '/releases' },
    { label: 'Roadmap', url: `${REPO}/blob/main/PROGRESS.md` },
    { label: 'Contribute', url: `${REPO}/blob/main/CONTRIBUTING.md` },
    { label: 'Report a problem', url: `${REPO}/issues` },
  ];
}
