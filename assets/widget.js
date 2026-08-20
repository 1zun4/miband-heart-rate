/*
 * Heart rate widget.
 *
 * Reads the live stream from /events and draws the gauge and the history
 * strip. Reconnects on its own, and says so on screen while it cannot reach
 * the server.
 */
(function () {
  "use strict";

  var root = document.querySelector(".hr");
  if (!root) return;

  var els = {
    value: root.querySelector(".hr__value"),
    status: root.querySelector(".hr__status"),
    ringFill: root.querySelector(".hr__ring-fill"),
    ringDot: root.querySelector(".hr__ring-dot"),
    sparkLine: root.querySelector(".hr__spark-line"),
    sparkArea: root.querySelector(".hr__spark-area"),
    scaleWindow: root.querySelector(".hr__scale-window"),
    scaleRange: root.querySelector(".hr__scale-range")
  };

  var settings = {
    historySeconds: Number(root.dataset.historySeconds) || 60,
    minBpm: Number(root.dataset.minBpm) || 50,
    maxBpm: Number(root.dataset.maxBpm) || 180
  };

  // Geometry of the ring, matched to the viewBox in the markup. The circle
  // declares pathLength="100", so dash values are percentages.
  var RING_CENTRE = 50;
  var RING_RADIUS = 45;
  var RING_LENGTH = 100;

  // Geometry of the sparkline viewBox.
  var SPARK_WIDTH = 300;
  var SPARK_HEIGHT = 100;
  // Never plot a window narrower than this, so a steady pulse stays a flat
  // line instead of being magnified into a mountain range.
  var MIN_SPAN_BPM = 12;

  var STATUS_TEXT = {
    live: "",
    "no-contact": "Not on wrist",
    stale: "No signal",
    offline: "Waiting for band"
  };

  // The server's clock minus ours. Sample timestamps come from the server.
  var clockOffset = 0;
  var history = [];
  var currentState = "offline";

  els.ringFill.style.strokeDashoffset = RING_LENGTH;

  function clamp(value, low, high) {
    return Math.min(high, Math.max(low, value));
  }

  function fraction(bpm) {
    var span = settings.maxBpm - settings.minBpm;
    if (span <= 0) return 0;
    return clamp((bpm - settings.minBpm) / span, 0, 1);
  }

  function renderGauge(sample, state) {
    var live = state === "live" || state === "no-contact";

    if (!live || !sample) {
      els.value.textContent = "--";
      els.ringFill.style.strokeDashoffset = RING_LENGTH;
      root.style.removeProperty("--hr-pulse-duration");
      return;
    }

    var filled = fraction(sample.bpm);
    els.value.textContent = String(sample.bpm);
    els.ringFill.style.strokeDashoffset = RING_LENGTH * (1 - filled);

    // Place the mark at the end of the arc. The ring is rotated -90deg in CSS,
    // so 0 here is the top of the circle.
    var angle = filled * 2 * Math.PI;
    els.ringDot.setAttribute("cx", RING_CENTRE + RING_RADIUS * Math.cos(angle));
    els.ringDot.setAttribute("cy", RING_CENTRE + RING_RADIUS * Math.sin(angle));

    // One pulse per beat.
    root.style.setProperty("--hr-pulse-duration", 60 / Math.max(sample.bpm, 30) + "s");
  }

  function renderHistory() {
    var now = Date.now() + clockOffset;
    var windowMs = settings.historySeconds * 1000;
    var oldest = now - windowMs;

    var points = history.filter(function (sample) {
      return sample.t >= oldest && sample.bpm > 0;
    });

    if (points.length === 0) {
      els.sparkLine.setAttribute("points", "");
      els.sparkArea.setAttribute("points", "");
      els.scaleRange.textContent = "";
      return;
    }

    var low = points[0].bpm;
    var high = points[0].bpm;
    for (var i = 1; i < points.length; i++) {
      if (points[i].bpm < low) low = points[i].bpm;
      if (points[i].bpm > high) high = points[i].bpm;
    }

    els.scaleRange.textContent = low === high ? String(low) : low + "–" + high;

    // Pad a narrow range out to the minimum span, centred on the data.
    var span = high - low;
    if (span < MIN_SPAN_BPM) {
      var padding = (MIN_SPAN_BPM - span) / 2;
      low -= padding;
      high += padding;
    }

    var coords = points.map(function (sample) {
      var x = ((sample.t - oldest) / windowMs) * SPARK_WIDTH;
      var y = SPARK_HEIGHT - ((sample.bpm - low) / (high - low)) * SPARK_HEIGHT;
      // Keep the stroke inside the box rather than clipped in half.
      return clamp(x, 0, SPARK_WIDTH).toFixed(1) + "," + clamp(y, 2, SPARK_HEIGHT - 2).toFixed(1);
    });

    els.sparkLine.setAttribute("points", coords.join(" "));

    var first = coords[0].split(",")[0];
    var last = coords[coords.length - 1].split(",")[0];
    els.sparkArea.setAttribute(
      "points",
      first + "," + SPARK_HEIGHT + " " + coords.join(" ") + " " + last + "," + SPARK_HEIGHT
    );
  }

  function setState(state) {
    currentState = state;
    root.dataset.state = state;
    els.status.textContent = STATUS_TEXT[state] || "";
  }

  function apply(snapshot) {
    clockOffset = snapshot.now - Date.now();
    settings.historySeconds = snapshot.settings.history_seconds;
    settings.minBpm = snapshot.settings.min_bpm;
    settings.maxBpm = snapshot.settings.max_bpm;

    els.scaleWindow.textContent = snapshot.settings.history_seconds + " s";

    history = snapshot.history || [];
    setState(snapshot.display);
    renderGauge(snapshot.current, snapshot.display);
    renderHistory();
  }

  /* ------------------------------------------------------------ transport */

  var retryDelay = 500;
  var MAX_RETRY_DELAY = 10000;
  var source = null;

  function connect() {
    source = new EventSource("/events");

    source.addEventListener("open", function () {
      retryDelay = 500;
    });

    source.addEventListener("snapshot", function (event) {
      apply(JSON.parse(event.data));
    });

    source.addEventListener("update", function (event) {
      apply(JSON.parse(event.data));
    });

    source.addEventListener("error", function () {
      // EventSource retries on its own, but only for network drops. Closing
      // and rebuilding covers the case where the server went away entirely.
      source.close();
      setState("offline");
      renderGauge(null, "offline");

      setTimeout(connect, retryDelay);
      retryDelay = Math.min(retryDelay * 2, MAX_RETRY_DELAY);
    });
  }

  // The history only slides out of the window with time, so repaint it even
  // when nothing new arrives.
  setInterval(renderHistory, 1000);

  // Recheck freshness locally so a silent server still turns the widget stale.
  setInterval(function () {
    if (currentState !== "live" && currentState !== "no-contact") return;
    var last = history[history.length - 1];
    var staleAfter = (Number(root.dataset.staleAfterSeconds) || 10) * 1000;
    if (!last || Date.now() + clockOffset - last.t > staleAfter) {
      setState("stale");
      renderGauge(null, "stale");
    }
  }, 1000);

  connect();
})();
