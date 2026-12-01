% Independently authored Latech article class. Executed by the Rust tokenizer.
% Native page/layout services remain deliberately smaller than upstream article.
\NeedsTeXFormat{LaTeX2e}
\ProvidesClass{article}[2026/10/12 v0.1 Latech native article]
\def\latech@size{10}
\def\latech@paper{letterpaper}
\def\latech@orientation{portrait}
\DeclareOption{10pt}{\def\latech@size{10}}
\DeclareOption{11pt}{\def\latech@size{11}}
\DeclareOption{12pt}{\def\latech@size{12}}
\DeclareOption{a4paper}{\def\latech@paper{a4paper}\paperwidth=210mm\paperheight=297mm}
\DeclareOption{a5paper}{\def\latech@paper{a5paper}\paperwidth=148mm\paperheight=210mm}
\DeclareOption{b5paper}{\def\latech@paper{b5paper}\paperwidth=176mm\paperheight=250mm}
\DeclareOption{letterpaper}{\def\latech@paper{letterpaper}\paperwidth=8.5in\paperheight=11in}
\DeclareOption{legalpaper}{\def\latech@paper{legalpaper}\paperwidth=8.5in\paperheight=14in}
\DeclareOption{executivepaper}{\def\latech@paper{executivepaper}\paperwidth=7.25in\paperheight=10.5in}
\DeclareOption{landscape}{\def\latech@orientation{landscape}\@tempdima=\paperwidth\paperwidth=\paperheight\paperheight=\@tempdima}
\DeclareOption*{\OptionNotUsed}
\ExecuteOptions{10pt,letterpaper}
\ProcessOptions\relax
\edef\f@size{\latech@size}
\latech@articleconfig{\latech@size}{\latech@paper}{\latech@orientation}
\let\maketitle\latech@native@maketitle
\let\section\latech@native@section
\let\subsection\latech@native@subsection
\let\subsubsection\latech@native@subsubsection
\endinput
