import { BootstrapContext, bootstrapApplication } from '@angular/platform-browser';
import { provideServerRendering } from '@angular/platform-server';

import { App } from './app/app';
import { appConfig } from './app/app.config';

/** Only used by `ng build`, which renders the page to HTML ahead of time. There is no server. */
export default (context: BootstrapContext) =>
  bootstrapApplication(App, { providers: [...appConfig.providers, provideServerRendering()] }, context);
