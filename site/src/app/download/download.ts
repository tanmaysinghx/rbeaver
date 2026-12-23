import { Component } from '@angular/core';
import { REPO, download } from '../links';

@Component({
  selector: 'app-download',
  templateUrl: './download.html',
  styleUrl: './download.css',
})
export class Download {
  protected readonly releases = `${REPO}/releases`;
  protected readonly systems = [
    {
      name: 'Windows',
      needs: 'Windows 10 or 11, 64-bit.',
      main: { label: 'Download installer', url: download('windows-x64-setup.exe') },
      others: [{ label: '.zip without installing', url: download('windows-x64.zip') }],
      firstStart: 'choose More info, then Run anyway.',
    },
    {
      name: 'macOS',
      needs: 'macOS 11 or newer, Apple silicon and Intel.',
      main: { label: 'Download .dmg', url: download('macos-universal.dmg') },
      others: [],
      firstStart: 'open it once, then choose Open Anyway in System Settings, under Privacy & Security.',
    },
    {
      name: 'Linux',
      needs: '64-bit, Ubuntu 22.04, Debian 12 or newer.',
      main: { label: 'Download AppImage', url: download('linux-x64.AppImage') },
      others: [
        { label: '.deb', url: download('linux-x64.deb') },
        { label: '.tar.gz', url: download('linux-x64.tar.gz') },
      ],
      firstStart: 'make the AppImage executable.',
    },
  ];
}
