import { Component } from '@angular/core';
import { RouterLink } from '@angular/router';
import { RELEASE, RELEASE_MACOS } from '../generated/release';
import { REPO, download } from '../links';

@Component({
  selector: 'app-download',
  imports: [RouterLink],
  templateUrl: './download.html',
  styleUrl: './download.css',
})
export class Download {
  /** Empty while nothing is published: buttons would lead nowhere. */
  protected readonly version = RELEASE.replace(/^v/, '');
  protected readonly repo = REPO;
  protected readonly releases = `${REPO}/releases`;
  protected readonly systems = [
    {
      name: 'Windows',
      soon: false,
      needs: 'Windows 10 or 11, 64-bit.',
      main: { label: 'Download installer', url: download('windows-x64-setup.exe') },
      others: [{ label: '.zip without installing', url: download('windows-x64.zip') }],
      kinds: 'An installer, or a .zip to run without installing.',
      firstStart: 'choose More info, then Run anyway.',
    },
    {
      name: 'macOS',
      soon: !RELEASE_MACOS,
      needs: 'macOS 11 or newer, Apple silicon and Intel.',
      main: { label: 'Download .dmg', url: download('macos-universal.dmg') },
      others: [],
      kinds: 'A .dmg disk image.',
      firstStart: 'open it once, then choose Open Anyway in System Settings, under Privacy & Security.',
    },
    {
      name: 'Linux',
      soon: false,
      needs: '64-bit, Ubuntu 22.04, Debian 12 or newer.',
      main: { label: 'Download AppImage', url: download('linux-x64.AppImage') },
      others: [
        { label: '.deb', url: download('linux-x64.deb') },
        { label: '.tar.gz', url: download('linux-x64.tar.gz') },
      ],
      kinds: 'An AppImage, a .deb package or a .tar.gz.',
      firstStart: 'make the AppImage executable.',
    },
  ];
}
