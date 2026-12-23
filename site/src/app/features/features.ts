import { Component } from '@angular/core';

@Component({
  selector: 'app-features',
  templateUrl: './features.html',
  styleUrl: './features.css',
})
export class Features {
  protected readonly more = [
    { title: 'Fetch as you scroll.', text: 'Results arrive in pages, or all at once when you ask.' },
    { title: 'Take the data with you.', text: 'Export to CSV, TSV, JSON, Markdown, SQL or Excel.' },
    { title: 'Commit when you’re ready.', text: 'Switch each connection between auto-commit and manual transactions.' },
    { title: 'Passwords stay in your keychain.', text: 'They are never written to a config file.' },
    { title: 'Read and edit routines.', text: 'Open the source of procedures, functions and triggers, then save it back.' },
    { title: 'The window keeps responding.', text: 'Every connection works on its own background thread.' },
  ];
}
