import { Component } from '@angular/core';
import { RouterLink } from '@angular/router';

@Component({
  selector: 'app-questions',
  imports: [RouterLink],
  templateUrl: './questions.html',
  styleUrl: './questions.css',
})
export class Questions {
  protected readonly questions = [
    {
      q: 'Is this made by the DBeaver team?',
      a: 'No. RBeaver is an independent project. It follows DBeaver’s layout but contains none of its code or artwork.',
      link: 'Coming from DBeaver',
      page: '/docs/from-dbeaver',
    },
    {
      q: 'Can I bring my connections?',
      a: 'Yes. File ▸ Import reads them from DBeaver. You enter the passwords again, because DBeaver stores them encrypted.',
      link: 'Set up connections',
      page: '/docs/connections',
    },
    {
      q: 'Is it ready for production?',
      a: 'Not yet. It is a pre-release, and some drivers have hardly been tested. If you must, use a read-only connection.',
      link: 'How RBeaver protects your data',
      page: '/docs/safety',
    },
    {
      q: 'What does it send over the internet?',
      a: 'There is no telemetry. Once a day it asks GitHub for a new version, which you can turn off. The AI assistant is off until you set it up.',
      link: 'What leaves your computer',
      page: '/docs/safety',
      fragment: 'what-leaves-your-computer',
    },
    {
      q: 'What does it cost?',
      a: 'Nothing. It is open source under the MIT or Apache 2.0 licence, at your option.',
      link: 'Build it yourself',
      page: '/docs/build',
    },
    {
      q: 'Something doesn’t work. What now?',
      a: 'Look through the common problems first. If yours isn’t there, report it on GitHub.',
      link: 'Troubleshooting',
      page: '/docs/troubleshooting',
    },
  ];
}
