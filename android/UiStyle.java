package com.romcomp.app;

import android.app.AlertDialog;
import android.content.Context;
import android.content.res.ColorStateList;
import android.graphics.drawable.GradientDrawable;
import android.graphics.drawable.InsetDrawable;
import android.graphics.drawable.RippleDrawable;
import android.graphics.drawable.StateListDrawable;
import android.widget.Button;
import android.widget.FrameLayout;
import android.widget.ProgressBar;
import android.widget.Spinner;

/** AutoComp's implementation of RetroShark's OLED Black UI standards. */
final class UiStyle {
    static final int WINDOW = 0xff000000;
    static final int TOOLBAR = 0xff0a0a0a;
    static final int KEY = 0xff161616;
    static final int SELECTED = 0xffe8e8e8;
    static final int DIVIDER = 0xff2a2a2a;
    static final int TEXT = 0xffffffff;
    static final int MUTED_TEXT = 0xffb8b8b8;
    private static final int DISABLED_TEXT = 0xff747474;

    private UiStyle() {}

    static int dp(Context context, int value) {
        return Math.round(value * context.getResources().getDisplayMetrics().density);
    }

    private static GradientDrawable surface(Context context, int fill, int edge) {
        GradientDrawable drawable = new GradientDrawable();
        drawable.setColor(fill);
        drawable.setCornerRadius(dp(context, 5));
        drawable.setStroke(dp(context, 1), edge);
        return drawable;
    }

    static void styleButton(Button button) {
        Context context = button.getContext();
        int[] disabled = {-android.R.attr.state_enabled};
        int[] focused = {android.R.attr.state_focused};
        int[] normal = {};
        StateListDrawable states = new StateListDrawable();
        states.addState(disabled, surface(context, TOOLBAR, TOOLBAR));
        states.addState(focused, surface(context, SELECTED, SELECTED));
        states.addState(normal, surface(context, KEY, DIVIDER));
        button.setBackgroundTintList(null);
        button.setBackground(new RippleDrawable(ColorStateList.valueOf(0x22909090), states, null));
        button.setTextColor(new ColorStateList(new int[][]{disabled, focused, normal},
            new int[]{DISABLED_TEXT, WINDOW, TEXT}));
        button.setDefaultFocusHighlightEnabled(false);
        button.setAllCaps(false);
        button.setTextSize(16);
        button.setMinHeight(dp(context, 48));
        button.setMinimumHeight(dp(context, 48));
        button.setPadding(dp(context, 12), dp(context, 4), dp(context, 12), dp(context, 4));
    }

    static void styleSpinner(Spinner spinner, FrameLayout frame) {
        Context context = spinner.getContext();
        spinner.setFocusable(true);
        spinner.setPopupBackgroundDrawable(surface(context, KEY, DIVIDER));
        frame.setBackground(surface(context, TOOLBAR, DIVIDER));
        spinner.setOnFocusChangeListener((view, focused) ->
            frame.setBackground(surface(context, TOOLBAR, focused ? SELECTED : DIVIDER)));
    }

    static void styleProgress(ProgressBar progress) {
        progress.setProgressTintList(ColorStateList.valueOf(SELECTED));
        progress.setIndeterminateTintList(ColorStateList.valueOf(SELECTED));
        progress.setProgressBackgroundTintList(ColorStateList.valueOf(DIVIDER));
    }

    static void showDialog(AlertDialog.Builder builder) {
        AlertDialog dialog = builder.show();
        Context context = dialog.getContext();
        if (dialog.getWindow() != null) {
            dialog.getWindow().setBackgroundDrawable(new InsetDrawable(
                surface(context, TOOLBAR, DIVIDER), dp(context, 16)));
        }
        for (int which : new int[]{AlertDialog.BUTTON_POSITIVE, AlertDialog.BUTTON_NEGATIVE}) {
            Button action = dialog.getButton(which);
            if (action != null && action.isShown()) styleButton(action);
        }
    }
}
