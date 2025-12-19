//! DAW-style unified control strip for editing FloatOrRange values.
//!
//! Visual design:
//! ```text
//! ┌─────┬─────────────────────────────────┐
//! │ C/R │ ═══════●═══════════════════════ │  (constant mode - single handle)
//! └─────┴─────────────────────────────────┘
//!
//! ┌─────┬─────────────────────────────────┐
//! │ C/R │ ════●══════════●════════════════ │  (range mode - two handles)
//! └─────┴─────────────────────────────────┘
//! ```
//!
//! Features:
//! - Toggle button switches between Constant (C) and Range (R) modes
//! - In constant mode: single scale with one value
//! - In range mode: two overlapping scales representing min/max
//! - Auto-preview on change with 100ms debounce
//! - Callbacks for value changes (e.g., to trigger `raw:sound_name` preview)

use crate::config::FloatOrRange;
use gtk4::glib;
use gtk4::prelude::*;
use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

/// DAW-style control strip for editing FloatOrRange values.
///
/// The control consists of:
/// - Toggle button: "C" (constant) or "R" (range) mode switcher
/// - Scale widget(s): Single slider for constant, dual sliders for range
///
/// CSS classes applied:
/// - `value-control-strip` - on container box
/// - `value-toggle` - on toggle button
/// - `value-slider` - on scale widgets
pub struct ValueControl {
    /// Root container for the entire control strip
    container: gtk4::Box,

    /// Display label (e.g., "Vol", "Pitch")
    label: String,

    /// Toggle button: switches between C (constant) and R (range)
    mode_toggle: gtk4::ToggleButton,

    /// Stack to switch between constant and range UI
    stack: gtk4::Stack,

    /// Constant mode: single scale
    constant_scale: gtk4::Scale,

    /// Range mode: container with two overlapping scales
    range_box: gtk4::Box,
    range_min_scale: gtk4::Scale,
    range_max_scale: gtk4::Scale,

    /// Bounds and step for the sliders
    min: f64,
    max: f64,
    step: f64,

    /// Debounce state: timer ID for pending callback
    debounce_timer: Rc<RefCell<Option<glib::SourceId>>>,

    /// Change callback storage
    on_change: Rc<RefCell<Option<Box<dyn Fn(FloatOrRange)>>>>,
}

impl ValueControl {
    /// Create a new value control widget.
    ///
    /// # Arguments
    /// * `label` - Display label (e.g., "Vol", "Pitch")
    /// * `min` - Minimum value for sliders
    /// * `max` - Maximum value for sliders
    /// * `step` - Step increment for sliders
    pub fn new(label: &str, min: f64, max: f64, step: f64) -> Self {
        // Container: horizontal box with toggle + slider area
        let container = gtk4::Box::new(gtk4::Orientation::Horizontal, 4);
        container.add_css_class("value-control-strip");

        // Toggle button: "C" (constant) or "R" (range)
        let mode_toggle = gtk4::ToggleButton::new();
        mode_toggle.set_label("C");
        mode_toggle.set_width_request(40);
        mode_toggle.add_css_class("value-toggle");

        // Stack to switch between constant and range UI
        let stack = gtk4::Stack::new();
        stack.set_transition_type(gtk4::StackTransitionType::Crossfade);
        stack.set_transition_duration(150);

        // Constant mode: single scale
        let constant_scale = gtk4::Scale::with_range(gtk4::Orientation::Horizontal, min, max, step);
        constant_scale.set_hexpand(true);
        constant_scale.set_draw_value(true);
        constant_scale.set_value_pos(gtk4::PositionType::Right);
        constant_scale.set_digits(2);
        constant_scale.add_css_class("value-slider");

        // Range mode: two overlapping scales
        // We use an overlay to stack min/max scales on top of each other
        let range_box = gtk4::Box::new(gtk4::Orientation::Vertical, 2);

        let range_min_scale = gtk4::Scale::with_range(gtk4::Orientation::Horizontal, min, max, step);
        range_min_scale.set_hexpand(true);
        range_min_scale.set_draw_value(true);
        range_min_scale.set_value_pos(gtk4::PositionType::Right);
        range_min_scale.set_digits(2);
        range_min_scale.add_css_class("value-slider");
        range_min_scale.add_css_class("value-slider-min");

        let range_max_scale = gtk4::Scale::with_range(gtk4::Orientation::Horizontal, min, max, step);
        range_max_scale.set_hexpand(true);
        range_max_scale.set_draw_value(true);
        range_max_scale.set_value_pos(gtk4::PositionType::Right);
        range_max_scale.set_digits(2);
        range_max_scale.add_css_class("value-slider");
        range_max_scale.add_css_class("value-slider-max");

        // Pack scales into range box (vertical layout)
        range_box.append(&range_min_scale);
        range_box.append(&range_max_scale);

        // Add both UIs to stack
        stack.add_named(&constant_scale, Some("constant"));
        stack.add_named(&range_box, Some("range"));
        stack.set_visible_child_name("constant");

        // Pack toggle + stack into container
        container.append(&mode_toggle);
        container.append(&stack);

        let control = Self {
            container,
            label: label.to_string(),
            mode_toggle,
            stack,
            constant_scale,
            range_box,
            range_min_scale,
            range_max_scale,
            min,
            max,
            step,
            debounce_timer: Rc::new(RefCell::new(None)),
            on_change: Rc::new(RefCell::new(None)),
        };

        // Wire up toggle button to switch stack pages
        control.connect_mode_toggle();

        control
    }

    /// Connect the mode toggle to switch between constant/range views
    fn connect_mode_toggle(&self) {
        let stack = self.stack.clone();
        let mode_toggle = self.mode_toggle.clone();
        let on_change = self.on_change.clone();
        let debounce_timer = self.debounce_timer.clone();

        // Clones for value extraction
        let constant_scale = self.constant_scale.clone();
        let range_min_scale = self.range_min_scale.clone();
        let range_max_scale = self.range_max_scale.clone();

        self.mode_toggle.connect_toggled(move |toggle| {
            let is_range = toggle.is_active();

            if is_range {
                // Switch to range mode
                toggle.set_label("R");
                stack.set_visible_child_name("range");
            } else {
                // Switch to constant mode
                toggle.set_label("C");
                stack.set_visible_child_name("constant");
            }

            // Trigger debounced callback
            Self::trigger_debounced_callback(
                &debounce_timer,
                &on_change,
                is_range,
                &constant_scale,
                &range_min_scale,
                &range_max_scale,
            );
        });
    }

    /// Set the value of the control (updates UI)
    pub fn set_value(&self, value: &FloatOrRange) {
        match value {
            FloatOrRange::Constant(v) => {
                self.mode_toggle.set_active(false);
                self.mode_toggle.set_label("C");
                self.stack.set_visible_child_name("constant");
                self.constant_scale.set_value(*v as f64);
            }
            FloatOrRange::Range { min, max } => {
                self.mode_toggle.set_active(true);
                self.mode_toggle.set_label("R");
                self.stack.set_visible_child_name("range");
                self.range_min_scale.set_value(*min as f64);
                self.range_max_scale.set_value(*max as f64);
            }
        }
    }

    /// Get the current value from the control (reads UI state)
    pub fn get_value(&self) -> FloatOrRange {
        if self.mode_toggle.is_active() {
            // Range mode
            let min = self.range_min_scale.value() as f32;
            let max = self.range_max_scale.value() as f32;
            FloatOrRange::Range { min, max }
        } else {
            // Constant mode
            let value = self.constant_scale.value() as f32;
            FloatOrRange::Constant(value)
        }
    }

    /// Connect a callback for value changes (with 100ms debounce).
    ///
    /// The callback will be invoked 100ms after the last change,
    /// allowing users to drag sliders without spamming preview sounds.
    pub fn connect_changed<F>(&self, f: F)
    where
        F: Fn(FloatOrRange) + 'static,
    {
        *self.on_change.borrow_mut() = Some(Box::new(f));

        // Connect to scale value changes
        let on_change = self.on_change.clone();
        let debounce_timer = self.debounce_timer.clone();
        let mode_toggle = self.mode_toggle.clone();

        // Clones for constant mode
        let constant_scale_clone = self.constant_scale.clone();
        let range_min_scale_clone = self.range_min_scale.clone();
        let range_max_scale_clone = self.range_max_scale.clone();

        self.constant_scale.connect_value_changed(move |_| {
            Self::trigger_debounced_callback(
                &debounce_timer,
                &on_change,
                mode_toggle.is_active(),
                &constant_scale_clone,
                &range_min_scale_clone,
                &range_max_scale_clone,
            );
        });

        // Clones for range min mode
        let on_change = self.on_change.clone();
        let debounce_timer = self.debounce_timer.clone();
        let mode_toggle = self.mode_toggle.clone();
        let constant_scale_clone = self.constant_scale.clone();
        let range_min_scale_clone = self.range_min_scale.clone();
        let range_max_scale_clone = self.range_max_scale.clone();

        self.range_min_scale.connect_value_changed(move |_| {
            Self::trigger_debounced_callback(
                &debounce_timer,
                &on_change,
                mode_toggle.is_active(),
                &constant_scale_clone,
                &range_min_scale_clone,
                &range_max_scale_clone,
            );
        });

        // Clones for range max mode
        let on_change = self.on_change.clone();
        let debounce_timer = self.debounce_timer.clone();
        let mode_toggle = self.mode_toggle.clone();
        let constant_scale_clone = self.constant_scale.clone();
        let range_min_scale_clone = self.range_min_scale.clone();
        let range_max_scale_clone = self.range_max_scale.clone();

        self.range_max_scale.connect_value_changed(move |_| {
            Self::trigger_debounced_callback(
                &debounce_timer,
                &on_change,
                mode_toggle.is_active(),
                &constant_scale_clone,
                &range_min_scale_clone,
                &range_max_scale_clone,
            );
        });
    }

    /// Trigger a debounced callback (100ms delay)
    ///
    /// Cancels any pending callback and schedules a new one.
    /// This prevents callback spam during slider dragging.
    fn trigger_debounced_callback(
        debounce_timer: &Rc<RefCell<Option<glib::SourceId>>>,
        on_change: &Rc<RefCell<Option<Box<dyn Fn(FloatOrRange)>>>>,
        is_range: bool,
        constant_scale: &gtk4::Scale,
        range_min_scale: &gtk4::Scale,
        range_max_scale: &gtk4::Scale,
    ) {
        // Cancel existing timer
        if let Some(timer_id) = debounce_timer.borrow_mut().take() {
            timer_id.remove();
        }

        // Extract current value
        let value = if is_range {
            let min = range_min_scale.value() as f32;
            let max = range_max_scale.value() as f32;
            FloatOrRange::Range { min, max }
        } else {
            let v = constant_scale.value() as f32;
            FloatOrRange::Constant(v)
        };

        // Schedule new callback in 100ms
        let on_change = on_change.clone();
        let debounce_timer_inner = debounce_timer.clone();
        let debounce_timer_outer = debounce_timer.clone();

        let timer_id = glib::timeout_add_local_once(Duration::from_millis(100), move || {
            // Clear timer ID
            debounce_timer_inner.borrow_mut().take();

            // Invoke callback if set
            if let Some(ref callback) = *on_change.borrow() {
                callback(value);
            }
        });

        *debounce_timer_outer.borrow_mut() = Some(timer_id);
    }

    /// Get the root widget for embedding in parent containers
    pub fn widget(&self) -> &gtk4::Box {
        &self.container
    }

    /// Get the label for this control
    pub fn label(&self) -> &str {
        &self.label
    }
}

// Manual Clone implementation (GTK widgets are clonable, callbacks are shared via Rc)
impl Clone for ValueControl {
    fn clone(&self) -> Self {
        Self {
            container: self.container.clone(),
            label: self.label.clone(),
            mode_toggle: self.mode_toggle.clone(),
            stack: self.stack.clone(),
            constant_scale: self.constant_scale.clone(),
            range_box: self.range_box.clone(),
            range_min_scale: self.range_min_scale.clone(),
            range_max_scale: self.range_max_scale.clone(),
            min: self.min,
            max: self.max,
            step: self.step,
            debounce_timer: self.debounce_timer.clone(),
            on_change: self.on_change.clone(),
        }
    }
}
