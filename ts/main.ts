/** Entry point for the site-status page. */
import { initBoard } from './board.js';
import { startRefresh } from './refresh.js';
import { startClocks } from './time.js';

document.documentElement.classList.add('js');
initBoard(true);
startClocks();
startRefresh();
