const { chromium } = require('playwright');
const { exec } = require('child_process');
const path = require('path');

async function run() {
  console.log('Starting local server...');
  // Use a more portable way to start the server that we can kill specifically
  const server = exec('npx http-server . -p 8080');
  
  await new Promise(resolve => setTimeout(resolve, 2000));

  const browser = await chromium.launch();
  const page = await browser.newPage();
  
  console.log('Opening http://localhost:8080/report.html');
  try {
    await page.goto('http://localhost:8080/report.html');
    console.log('Waiting for graph layout...');
    await page.waitForTimeout(5000);

    const data = await page.evaluate(() => {
      return {
        count: window.cy ? window.cy.elements().length : 0,
        canvas: document.querySelector('#cy canvas') !== null
      };
    });
    
    console.log(`Test Result: Elements=${data.count}, CanvasFound=${data.canvas}`);
    await page.screenshot({ path: 'debug_screenshot.png' });
  } catch (e) {
    console.error(`Test failed: ${e.message}`);
  }

  await browser.close();
  
  console.log('Shutting down server...');
  server.kill(); 
  process.exit(0);
}

run();
