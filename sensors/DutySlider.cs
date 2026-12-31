// A session-local input only. The hardware worker samples the latest value.
using System;
using System.Drawing;
using System.Drawing.Drawing2D;
using System.Windows.Forms;

internal sealed class DutySlider : Control
{
    private int value = 60, minimum = 40;
    private bool dragging;
    internal event Action Changed;

    internal DutySlider()
    {
        SetStyle(ControlStyles.Selectable | ControlStyles.UserPaint | ControlStyles.AllPaintingInWmPaint |
            ControlStyles.ResizeRedraw | ControlStyles.OptimizedDoubleBuffer, true);
        Cursor = Cursors.Hand;
        TabStop = true;
        AccessibleRole = AccessibleRole.Slider;
        AccessibleName = "手动目标占空比";
        AccessibleDescription = "方向键调整 1%，翻页键调整 5%，Home 和 End 调整到下限或满速。";
    }

    internal int Minimum
    {
        get { return minimum; }
        set
        {
            if (value < 40 || value > 100) throw new ArgumentOutOfRangeException("value");
            minimum = value;
            Value = this.value;
            Invalidate();
        }
    }

    internal int Value
    {
        get { return value; }
        set
        {
            int next = Math.Max(minimum, Math.Min(100, value));
            if (this.value == next) return;
            this.value = next;
            if (Changed != null) Changed();
            if (IsHandleCreated) AccessibilityNotifyClients(AccessibleEvents.ValueChange, -1);
            Invalidate();
        }
    }

    private sealed class SliderInfo : ControlAccessibleObject
    {
        private readonly DutySlider slider;
        internal SliderInfo(DutySlider owner) : base(owner) { slider = owner; }
        public override string Value
        {
            get { return slider.Value + "%"; }
            set
            {
                int next;
                if (slider.Enabled && value != null && Int32.TryParse(value.TrimEnd('%'), out next)
                    && next >= slider.Minimum && next <= 100) slider.Value = next;
            }
        }
    }

    protected override AccessibleObject CreateAccessibilityInstance() { return new SliderInfo(this); }
    private int PaddingX { get { return Math.Max(5, Height / 3); } }

    protected override void OnPaint(PaintEventArgs e)
    {
        var g = e.Graphics;
        g.SmoothingMode = SmoothingMode.AntiAlias;
        int y = Height / 2, left = PaddingX, right = Width - left;
        int x = left + (right - left) * (value - minimum) / Math.Max(1, 100 - minimum);
        int radius = Math.Max(4, Height / 4);
        Color accent = Enabled ? Color.FromArgb(0, 131, 118) : Color.FromArgb(134, 166, 167);
        using (var rail = new Pen(Color.FromArgb(224, 235, 235), Math.Max(3, Height / 7)))
        using (var fill = new Pen(accent, rail.Width))
        using (var thumb = new SolidBrush(accent))
        {
            rail.StartCap = rail.EndCap = fill.StartCap = fill.EndCap = LineCap.Round;
            g.DrawLine(rail, left, y, right, y);
            if (x > left) g.DrawLine(fill, left, y, x, y);
            g.FillEllipse(thumb, x - radius, y - radius, radius * 2, radius * 2);
            int inner = radius / 2;
            g.FillEllipse(Brushes.White, x - inner, y - inner, inner * 2, inner * 2);
        }
        if (Focused && ShowFocusCues) ControlPaint.DrawFocusRectangle(g, ClientRectangle);
    }

    private void MoveTo(int x)
    {
        double fraction = (x - PaddingX) / (double)Math.Max(1, Width - PaddingX * 2);
        Value = minimum + (int)Math.Round(fraction * (100 - minimum));
    }

    protected override void OnMouseDown(MouseEventArgs e)
    {
        base.OnMouseDown(e);
        if (e.Button != MouseButtons.Left || !Enabled) return;
        Focus();
        Capture = true;
        dragging = true;
        MoveTo(e.X);
    }

    protected override void OnMouseMove(MouseEventArgs e)
    {
        base.OnMouseMove(e);
        if (Enabled && Capture && dragging) MoveTo(e.X);
    }

    protected override void OnMouseUp(MouseEventArgs e)
    {
        // WM_MOUSEMOVE can be coalesced. Commit the actual release point
        // even if the last move notification did not arrive.
        if (e.Button == MouseButtons.Left)
        {
            if (Enabled && dragging) MoveTo(e.X);
            dragging = false;
            Capture = false;
        }
        base.OnMouseUp(e);
    }

    protected override void OnMouseCaptureChanged(EventArgs e)
    {
        if (!Capture) dragging = false;
        base.OnMouseCaptureChanged(e);
    }

    protected override void OnEnabledChanged(EventArgs e)
    {
        if (!Enabled) Capture = false;
        base.OnEnabledChanged(e);
        Invalidate();
    }

    protected override void OnGotFocus(EventArgs e) { base.OnGotFocus(e); Invalidate(); }
    protected override void OnLostFocus(EventArgs e) { base.OnLostFocus(e); Invalidate(); }
    protected override bool IsInputKey(Keys key)
    {
        return key == Keys.Left || key == Keys.Right || key == Keys.Up || key == Keys.Down ||
            key == Keys.Home || key == Keys.End || key == Keys.PageUp || key == Keys.PageDown || base.IsInputKey(key);
    }
    protected override void OnKeyDown(KeyEventArgs e)
    {
        base.OnKeyDown(e);
        if (!Enabled || e.Modifiers != Keys.None) return;
        switch (e.KeyCode)
        {
            case Keys.Left: case Keys.Down: Value--; break;
            case Keys.Right: case Keys.Up: Value++; break;
            case Keys.PageDown: Value -= 5; break;
            case Keys.PageUp: Value += 5; break;
            case Keys.Home: Value = minimum; break;
            case Keys.End: Value = 100; break;
            default: return;
        }
        e.Handled = true;
    }
}
