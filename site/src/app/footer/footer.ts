import { Component } from '@angular/core';
import { REPO } from '../links';

@Component({
  selector: 'app-footer',
  templateUrl: './footer.html',
  styleUrl: './footer.css',
})
export class Footer {
  protected readonly links = [
    { label: 'Source', url: REPO },
    { label: 'Roadmap', url: `${REPO}/blob/main/PROGRESS.md` },
    { label: 'Contribute', url: `${REPO}/blob/main/CONTRIBUTING.md` },
    { label: 'Report a problem', url: `${REPO}/issues` },
  ];
}
