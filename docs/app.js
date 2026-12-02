/**
 * ShareDash — Application Logic
 * Vanilla JavaScript, zero dependencies
 */

document.addEventListener('DOMContentLoaded', () => {
  initNavbar();
  initSpeedCalculator();
  initArchitectureTabs();
  initDemoTabs();
  initFaqAccordion();
  initGitHubStars();
  initScrollReveal();
});

/* ==========================================================================
   1. Navbar — Scroll State & Mobile Menu
   ========================================================================== */
function initNavbar() {
  const nav = document.querySelector('.nav');
  const mobileMenuBtn = document.getElementById('mobileMenuBtn');
  const navLinks = document.getElementById('navLinks');
  const navLinkItems = document.querySelectorAll('.nav__links a');

  // Scroll spy
  let ticking = false;
  window.addEventListener('scroll', () => {
    if (!ticking) {
      requestAnimationFrame(() => {
        const scrollY = window.scrollY;

        // Compact nav on scroll
        if (scrollY > 40) {
          nav?.classList.add('scrolled');
        } else {
          nav?.classList.remove('scrolled');
        }

        // Active section highlight
        const sections = document.querySelectorAll('section[id]');
        const scrollPos = scrollY + 100;
        let currentSection = '';

        sections.forEach(sec => {
          const top = sec.offsetTop;
          const height = sec.offsetHeight;
          if (scrollPos >= top && scrollPos < top + height) {
            currentSection = sec.getAttribute('id');
          }
        });

        navLinkItems.forEach(link => {
          link.classList.remove('active');
          if (link.getAttribute('href') === `#${currentSection}`) {
            link.classList.add('active');
          }
        });

        ticking = false;
      });
      ticking = true;
    }
  });

  // Mobile menu toggle
  if (mobileMenuBtn && navLinks) {
    mobileMenuBtn.addEventListener('click', () => {
      navLinks.classList.toggle('open');
      const isOpen = navLinks.classList.contains('open');
      mobileMenuBtn.setAttribute('aria-expanded', isOpen);
    });

    navLinkItems.forEach(link => {
      link.addEventListener('click', () => {
        navLinks.classList.remove('open');
        mobileMenuBtn.setAttribute('aria-expanded', 'false');
      });
    });
  }
}

/* ==========================================================================
   2. Speed Calculator
   ========================================================================== */
function initSpeedCalculator() {
  const slider = document.getElementById('fileSizeSlider');
  const sizeDisplay = document.getElementById('calcSizeDisplay');
  const timeSavedVal = document.getElementById('timeSavedVal');

  const etaEls = {
    multipath: document.getElementById('etaShareDashMultipath'),
    quickShare: document.getElementById('etaQuickShare'),
    airDrop: document.getElementById('etaAirDrop'),
    localSend: document.getElementById('etaLocalSend'),
    bluetooth: document.getElementById('etaBluetooth'),
  };

  const barEls = {
    multipath: document.getElementById('barShareDashMultipath'),
    quickShare: document.getElementById('barQuickShare'),
    airDrop: document.getElementById('barAirDrop'),
    localSend: document.getElementById('barLocalSend'),
    bluetooth: document.getElementById('barBluetooth'),
  };

  const SPEEDS = {
    multipath: 100.0,
    quickShare: 42.0,
    airDrop: 38.0,
    localSend: 32.0,
    bluetooth: 2.0,
  };

  function formatTime(seconds) {
    if (seconds < 60) return `${seconds.toFixed(1)}s`;
    const mins = Math.floor(seconds / 60);
    const secs = (seconds % 60).toFixed(0);
    return `${mins}m ${secs}s`;
  }

  function update() {
    if (!slider) return;
    const sizeGB = parseFloat(slider.value);
    const sizeMB = sizeGB * 1024;

    // Display
    if (sizeDisplay) {
      if (sizeGB < 1) {
        sizeDisplay.textContent = `${(sizeGB * 1000).toFixed(0)} MB`;
      } else {
        sizeDisplay.textContent = `${sizeGB.toFixed(1)} GB`;
      }
    }

    // Durations
    const times = {};
    for (const [key, speed] of Object.entries(SPEEDS)) {
      times[key] = sizeMB / speed;
    }

    // ETAs
    for (const [key, el] of Object.entries(etaEls)) {
      if (el) el.textContent = formatTime(times[key]);
    }

    // Time saved vs Quick Share
    if (timeSavedVal) {
      timeSavedVal.textContent = formatTime(times.quickShare - times.multipath);
    }

    // Bars: Lower is better (Transfer Duration).
    // Normalize against LocalSend at 75% width so Bluetooth (taking 23+ minutes) maxes at 100%.
    // Shorter bar = less waiting time = faster transfer!
    const benchmarkNorm = times.localSend / 0.75;
    if (barEls.multipath) barEls.multipath.style.width = `${Math.max(6, Math.min(100, (times.multipath / benchmarkNorm) * 100))}%`;
    if (barEls.quickShare) barEls.quickShare.style.width = `${Math.min(100, (times.quickShare / benchmarkNorm) * 100)}%`;
    if (barEls.airDrop) barEls.airDrop.style.width = `${Math.min(100, (times.airDrop / benchmarkNorm) * 100)}%`;
    if (barEls.localSend) barEls.localSend.style.width = `${Math.min(100, (times.localSend / benchmarkNorm) * 100)}%`;
    if (barEls.bluetooth) barEls.bluetooth.style.width = '100%';
  }

  if (slider) {
    slider.addEventListener('input', update);
    update();
  }
}

/* ==========================================================================
   3. Architecture Tabs
   ========================================================================== */
function initArchitectureTabs() {
  const tabs = document.querySelectorAll('.arch__tab');
  const contents = document.querySelectorAll('.arch__content');

  tabs.forEach(tab => {
    tab.addEventListener('click', () => {
      const targetId = `tab-${tab.getAttribute('data-tab')}`;
      tabs.forEach(t => t.classList.remove('active'));
      contents.forEach(c => c.classList.remove('active'));
      tab.classList.add('active');
      const target = document.getElementById(targetId);
      if (target) target.classList.add('active');
    });
  });
}

/* ==========================================================================
   4. App Demo Tabs
   ========================================================================== */
function initDemoTabs() {
  const tabList = document.querySelector('.demo__tabs');
  const tabs = Array.from(tabList.querySelectorAll('[role="tab"]'));
  const panels = tabs.map(tab => document.getElementById(tab.getAttribute('aria-controls')));

  function selectTab(index) {
    tabs.forEach((tab, tabIndex) => {
      const selected = tabIndex === index;
      tab.setAttribute('aria-selected', String(selected));
      tab.tabIndex = selected ? 0 : -1;
      panels[tabIndex].hidden = !selected;
    });
  }

  tabs.forEach((tab, index) => {
    const panel = panels[index];
    panel.setAttribute('role', 'tabpanel');
    panel.setAttribute('aria-labelledby', tab.id);
    panel.tabIndex = 0;

    tab.addEventListener('click', () => selectTab(index));
    tab.addEventListener('keydown', event => {
      let nextIndex;
      switch (event.key) {
        case 'ArrowLeft':
          nextIndex = (index - 1 + tabs.length) % tabs.length;
          break;
        case 'ArrowRight':
          nextIndex = (index + 1) % tabs.length;
          break;
        case 'Home':
          nextIndex = 0;
          break;
        case 'End':
          nextIndex = tabs.length - 1;
          break;
        default:
          return;
      }

      event.preventDefault();
      selectTab(nextIndex);
      tabs[nextIndex].focus();
    });
  });

  selectTab(0);
  tabList.hidden = false;
}

/* ==========================================================================
   5. FAQ Accordion
   ========================================================================== */
function initFaqAccordion() {
  const items = document.querySelectorAll('.faq__item');

  items.forEach(item => {
    const btn = item.querySelector('.faq__question');
    if (btn) {
      btn.addEventListener('click', () => {
        const isOpen = item.classList.contains('open');
        items.forEach(other => {
          if (other !== item) {
            other.classList.remove('open');
            other.querySelector('.faq__question')?.setAttribute('aria-expanded', 'false');
          }
        });
        item.classList.toggle('open', !isOpen);
        btn.setAttribute('aria-expanded', !isOpen);
      });
    }
  });
}

/* ==========================================================================
   6. GitHub Stars
   ========================================================================== */
function initGitHubStars() {
  const badge = document.getElementById('ghStarsCount');
  if (!badge) return;

  fetch('https://api.github.com/repos/SamSunny4/ShareDash')
    .then(res => {
      if (!res.ok) throw new Error('API limit');
      return res.json();
    })
    .then(data => {
      if (data && typeof data.stargazers_count === 'number') {
        badge.textContent = `${data.stargazers_count}`;
      }
    })
    .catch(() => {
      badge.textContent = 'MIT';
    });
}

/* ==========================================================================
   7. Scroll Reveal
   ========================================================================== */
function initScrollReveal() {
  const prefersReducedMotion = window.matchMedia('(prefers-reduced-motion: reduce)').matches;
  if (prefersReducedMotion || !('IntersectionObserver' in window)) return;

  const elements = document.querySelectorAll('.reveal');
  if (!elements.length) return;

  const observer = new IntersectionObserver((entries) => {
    entries.forEach(entry => {
      if (entry.isIntersecting) {
        entry.target.classList.add('visible');
        observer.unobserve(entry.target);
      }
    });
  }, {
    threshold: 0.1,
    rootMargin: '0px 0px -40px 0px'
  });

  document.documentElement.classList.add('has-scroll-reveal');
  elements.forEach(el => observer.observe(el));
}
