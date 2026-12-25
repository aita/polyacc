package com.example.stmts;

/** An enumeration of the package of host.types. */
public enum Sign {
    PLUS("+"),
    MINUS("-");

    private final String text;

    Sign(String text) {
        this.text = text;
    }

    @Override
    public String toString() {
        return text;
    }
}
