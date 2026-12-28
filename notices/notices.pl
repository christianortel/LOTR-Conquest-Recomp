#!/usr/bin/perl
# Writes THIRD-PARTY-NOTICES.txt, LIBRARIES.tsv and FLAGS.txt for one program.
# Asks cargo which libraries are linked in, takes their licence texts from
# cargo's local copies. Works offline. Ends with an error if a library has no
# text for its licence, or a licence that nobody has looked at yet.
use strict; use warnings; use JSON::PP; use Getopt::Long; use File::Basename; use File::Find; use Cwd 'abs_path';
my ($manifest, $package, $target, $title, $out, $program); my $game = 0;
GetOptions('manifest=s'=>\$manifest, 'package=s'=>\$package, 'target=s'=>\$target, 'title=s'=>\$title, 'out=s'=>\$out, 'game'=>\$game, 'program=s'=>\$program) or die;
my $here = dirname(abs_path($0)); my (@errors, @flags);

# --- Rules. Everything that needed a person's eye is here. -------------------
# Licences that allow handing out programs when their notice travels along,
# in the order in which one is taken when a library offers a choice.
my @good = qw(MIT Zlib 0BSD BSD-3-Clause BSD-2-Clause BSL-1.0 Apache-2.0 Unicode-3.0 Ubuntu-font-1.0 OFL-1.1 ISC);
my %rank; @rank{@good} = 0..$#good;
# How a text shows which licence it is.
my %looks = (
 'MIT' => qr/Permission is hereby granted, free of charge, to any\s+person obtaining a\s+copy\s+of\s+this\s+software and associated/i,
 'Apache-2.0' => qr/Apache License\s+Version 2\.0, January 2004/i,
 'BSD-3-Clause' => qr/Redistribution and use in source and binary forms.*(?:Neither the name|names? of).*endorse/is,
 'BSD-2-Clause' => qr/Redistribution and use in source and binary forms/i,
 'Zlib' => qr/provided 'as-is', without any express/i, 'BSL-1.0' => qr/Boost Software License/i,
 'Unicode-3.0' => qr/UNICODE LICENSE V3/i, 'OFL-1.1' => qr/SIL OPEN FONT LICENSE/i,
 'Ubuntu-font-1.0' => qr/UBUNTU FONT LICENCE/i, '0BSD' => qr/Permission to use, copy, modify, and\/?o?r? ?distribute/i, 'ISC' => qr/Permission to use, copy, modify/i);
# Texts missing from a package: name => [version looked at, texts].
my %missing = (
 (map { $_->[0] => [$_->[1], ['MIT','accesskit-MIT.txt'], ['BSD-3-Clause','accesskit-chromium.txt'], ['authors','accesskit-AUTHORS.txt']] }
   ['accesskit','0.25.2'], ['accesskit_consumer','0.39.3'], ['accesskit_windows','0.35.3']),
 'accesskit_winit' => ['0.34.3', ['Apache-2.0','accesskit-APACHE.txt'], ['authors','accesskit-AUTHORS.txt']],
 (map { $_ => ['0.38.1', ['MIT','egui-MIT.txt']] } qw(ecolor egui egui-winit emath epaint)),
 'profiling' => ['1.0.18', ['MIT','profiling-MIT.txt']],
 'clipboard-win' => ['5.5.1', ['BSL-1.0','clipboard-win-BSL.txt']],
);
# Texts beside the package's own: work of others inside a library.
my %more = ('vello_cpu' => ['0.4.0', ['work of others inside','tiny-skia-BSD.txt']]);
# Notices that stand in the source: name => [version, file, first line, last line].
my %inline = (
 'cursor-icon' => ['1.2.0', 'src/lib.rs', qr/^\/\/ This file contains a portion of the CSS/, qr/END OF W3C SHORT NOTICE/],
 'winit' => ['0.30.13', 'src/keyboard.rs', qr/^\/\/ This file contains a substantial portion/, qr/END OF W3C SHORT NOTICE/],
 'read-fonts' => ['0.46.0', 'data/glyphlist.txt', qr/^# -{10}/, qr/ADVISED OF THE POSSIBILITY|OF SUCH DAMAGE/],
);
# Licence files that belong to parts which this program does not contain.
my %skip = ('rfd' => qr/xdg_desktop_portal/, 'tracing-core' => qr/spin/, 'epaint_default_fonts' => qr/OFL|emoji-icon-font-mit/);
# The default fonts of egui: files in the program, by their switch.
my %fonts = ('default' => ['Hack-Regular.txt','UFL.txt','emoji-icon-font-mit-license.txt'], 'monochrome_emoji_fonts' => ['OFL.txt']);

# --- Helpers -----------------------------------------------------------------
sub slurp { my $f = shift; open my $h, '<:raw', $f or die "$f: $!"; local $/; my $t = <$h>; $t = '' unless defined $t; $t =~ s/^\xef\xbb\xbf//; $t =~ s/\r\n?/\n/g; $t }
sub write_file { my ($f, $t) = @_; $t =~ s/\n/\r\n/g; open my $h, '>:raw', $f or die "$f: $!"; print $h $t; close $h }
sub tidy { my $t = shift; $t =~ s/[ \t]+$//mg; $t =~ s/\A\n+//; $t =~ s/\n+\z/\n/; $t }
my (%text, @order, %texts_of, %nameless); # the same text is printed once
sub add { my ($who, $what, $t) = @_; $t = tidy($t); (my $k = $t) =~ s/\s+/ /g; push @order, $k unless $text{$k};
  $text{$k}{text} //= $t; push @{$text{$k}{who}}, $who unless grep { $_ eq $who } @{$text{$k}{who} // []}; push @{$texts_of{$who}}, $t; $text{$k}{what}{$what} = 1 }
sub run { my $c = join ' ', map { "\"$_\"" } @_; my $t = `$c`; die "failed: $c" if $?; $t }

# "(MIT OR Apache-2.0) AND OFL-1.1" => the licences to follow, best choice first.
sub choose { my $s = shift; $s =~ s/\//  OR /g; my @t = $s =~ /\(|\)|[^\s()]+/g; my ($or, $and, $one);
  $one = sub { my $x = shift @t // ''; if ($x eq '(') { my $r = $or->(); shift @t; return $r } [$x] };
  $and = sub { my $r = $one->(); while (@t && $t[0] eq 'AND') { shift @t; $r = [@$r, @{$one->()}] } $r };
  $or = sub { my @r = ($and->()); while (@t && $t[0] eq 'OR') { shift @t; push @r, $and->() }
    my $cost = sub { my $m = 0; for (@{$_[0]}) { my $c = $rank{$_} // 1000; $m = $c if $c > $m } $m };
    (sort { $cost->($a) <=> $cost->($b) } @r)[0] };
  @{$or->()} }

# --- Which libraries are in the program --------------------------------------
my @cargo = ('cargo', 'tree', '--offline', '--locked', '--manifest-path', $manifest, '-p', $package, '--target', $target, '--prefix', 'none', '-f');
my %in; my %build;
sub tree { my ($edges) = @_; my %r; for (split /\n/, run(@cargo, '{p}~{f}', '-e', $edges)) { s/ \(\*\)$//; my ($p, $f) = split /~/; my ($n, $v) = $p =~ /^(\S+) v(\S+)/ or next; $r{"$n $v"} = $f // '' } %r }
%in = tree('normal,no-proc-macro'); my %all = tree('normal,build'); delete @all{keys %in}; 
my $meta = decode_json(run('cargo', 'metadata', '--offline', '--locked', '--format-version', '1', '--manifest-path', $manifest, '--filter-platform', $target));
my %pack = map { ("$_->{name} $_->{version}" => $_) } @{$meta->{packages}};
my @rows; my $own = 0;
for my $id (sort keys %in) {
  my $p = $pack{$id} or do { push @errors, "$id: not known to cargo metadata"; next };
  if (!$p->{source}) { $own++; next }
  my $name = $p->{name}; (my $dir = $p->{manifest_path}) =~ tr{\\}{/}; $dir = dirname($dir); my $lic = $p->{license} // '';
  my @take = choose($lic); push @errors, "$id: no licence named" unless $lic;
  for (@take) { push @errors, "$id: licence $_ is not on the list of looked-at licences" unless exists $rank{$_} }
  push @flags, "$id: offers $lic; $take[0] is taken, the other licence must not be." if $lic =~ /GPL/;
  push @flags, "$id: does not come from crates.io ($p->{source})" unless $p->{source} =~ /crates\.io-index/;
  my @files; find({ no_chdir => 1, wanted => sub { my $f = $_; return unless -f $f; (my $r = $f) =~ s/^\Q$dir\E\/?//; return if $r =~ m{(^|/)(tests?|benches|examples|target)/}i;
     push @files, $r if basename($r) =~ /^(.*licen[cs]e.*|copying.*|copyright.*|notices?(\..*)?|authors(\..*)?|unlicense.*|ofl.*|ufl.*)$/i && $r !~ /\.rs$/ } }, $dir);
  my %t = map { $_ => slurp("$dir/$_") } sort @files;
  delete $t{$_} for grep { $skip{$name} && /$skip{$name}/ } keys %t;
  my %done; my @used;
  if ($name eq 'epaint_default_fonts') { # texts are chosen by the fonts really in the program
    my @f = @{$fonts{default}}; push @f, @{$fonts{monochrome_emoji_fonts}} if $in{$id} =~ /monochrome/;
    for (@f) { add("$id (fonts)", 'fonts', slurp("$dir/fonts/$_")); push @used, $_ }
    @take = ('MIT', 'Ubuntu-font-1.0', $in{$id} =~ /monochrome/ ? 'OFL-1.1' : ()); $done{$_} = 1 for @take;
    add("$id (fonts)", 'fonts', "Font \"Ubuntu Light\": Copyright 2011 Canonical Ltd. Licensed under the Ubuntu Font Licence 1.0.\n");
    add($id, 'MIT', slurp("$here/texts/egui-MIT.txt")); push @flags, "$id: fonts were looked at in version 0.38.1, now $p->{version}" if $p->{version} ne '0.38.1';
  }
  for my $l (@take) { next if $done{$l}; my @f = grep { $t{$_} =~ ($looks{$l} // qr/(?!)/) } sort keys %t;
    # A file that carries several licences is taken only if no file of its own exists.
    my @exact = grep { my $f = $_; !grep { $_ ne $l && !($l eq 'BSD-2-Clause' && $_ eq 'BSD-3-Clause') && !($l eq 'BSD-3-Clause' && $_ eq 'BSD-2-Clause') && $t{$f} =~ $looks{$_} } keys %looks } @f; @f = @exact if @exact;
    for (@f) { add($id, $l, $t{$_}); push @used, $_; $done{$l} = 1 } }
  for (grep { /(^|\/)(notice|copyright|authors)/i || /LIBM/ } sort keys %t) { add($id, 'notice', $t{$_}); push @used, $_ }
  for my $set (\%missing, \%more) { my $m = $set->{$name} or next; my ($v, @m) = @$m;
    push @flags, "$id: the text in texts/ was taken from version $v; look whether it still fits" if $v ne $p->{version};
    for (@m) { my ($l, $f) = @$_; add($id, $l, slurp("$here/texts/$f")); $done{$l} = 1; push @used, "texts/$f" } }
  if (my $m = $inline{$name}) { my ($v, $f, $from, $to) = @$m; my ($on, @l) = 0;
    for (split /\n/, slurp("$dir/$f")) { $on = 1 if !$on && /$from/; if ($on) { my $end = /$to/; s/^(\/\/|#) ?//; push @l, $_; $on = 2, last if $end } }
    if ($on == 2) { add($id, 'work of others inside', join("\n", @l) . "\n"); push @used, "$f (comment)" } else { push @errors, "$id: the notice in $f was not found" }
    push @flags, "$id: the notice in its source was looked at in version $v" if $v ne $p->{version} }
  my $authors = join '; ', map { s/\s*<[^>]*>//r } @{$p->{authors}};
  $nameless{$id} = $authors || "the authors at " . ($p->{repository} // "crates.io") unless grep { /copyright\s*(\(c\)|©|\d{4})/i } @{$texts_of{$id} // []};
  for (@take) { push @errors, "$id: no text found for $_" unless $done{$_} }
  my $repo = $p->{repository} // '';
  push @rows, [$name, $p->{version}, $lic, join(' + ', @take), "https://crates.io/crates/$name/$p->{version}", $repo, $authors, join(', ', @used)];
}

# --- Rust's own library ------------------------------------------------------
my ($rustc) = run('rustc', '--version') =~ /^(.*?)\s*$/; my $sys = run('rustc', '--print', 'sysroot'); $sys =~ s/\s+$//; $sys =~ tr{\\}{/};
my $html = slurp("$sys/share/doc/rust/COPYRIGHT-library.html"); my @std;
sub plain { my $h = shift; $h =~ s/<[^>]*>//g; $h =~ s/&#(\d+);/chr $1/ge; $h =~ s/&lt;/</g; $h =~ s/&gt;/>/g; $h =~ s/&quot;/"/g; $h =~ s/&amp;/&/g; $h }
my %vers; for my $f (glob("\"$sys/lib/rustlib/$target/lib/*.rlib\"")) { next if basename($f) =~ /^lib(getopts|test|proc_macro|profiler)/; my $b = slurp($f); $vers{$1} = 1 while $b =~ /\b([a-z][a-z_-]*-\d+\.\d+\.\d+)[\\\/]+src/g }
my ($tree) = $html =~ /(<h2 id="in-tree-files">.*?)<h2 id="out-of-tree/s; $tree = plain($tree // ''); $tree =~ s/^\s+//mg; push @errors, 'Rust: notices of its own files not found' unless $tree =~ /Rust Project Developers/;
add("Rust standard library", 'notice', "$tree");
my ($mit) = grep { /Permission is hereby granted/ } map { -f $_ ? slurp($_) : () } "$sys/share/doc/rust/licenses/MIT.txt"; push @errors, 'Rust: MIT text not found' unless $mit;
add("Rust standard library", 'MIT', "The Rust Standard Library\nCopyright (c) The Rust Project Developers (see https://thanks.rust-lang.org)\n\n" . ($mit // ''));
add("Rust standard library", 'Unicode-3.0', slurp("$here/texts/Unicode-3.0.txt")); add("Rust standard library", 'work of others inside', slurp("$here/texts/rust-libm.txt"));
push @rows, ['Rust standard library', $rustc =~ /(\d+\.\d+\.\d+)/, 'MIT OR Apache-2.0', 'MIT', 'https://www.rust-lang.org', 'https://github.com/rust-lang/rust', 'The Rust Project Developers', 'share/doc/rust'];
push @errors, "Rust: the libraries inside its own were not found" unless $vers{(grep { /^hashbrown/ } keys %vers)[0] // ""};
for my $v (sort keys %vers) { my ($part) = $html =~ /<h3>[^<]*\Q$v\E<\/h3>(.*?)(?=<h3>|\z)/s; unless ($part) { push @errors, "Rust: $v is not in its list of notices"; next }
  my ($lic) = $part =~ /License:<\/b>\s*([^<]*)/; my ($a) = $part =~ /Authors:<\/b>\s*(.*?)<\/p>/s; my @t = choose($lic); my $found = 0; my ($n, $ver) = $v =~ /^(.*)-([\d.]+)$/;
  while ($part =~ /<summary><code>([^<]*)<\/code><\/summary>\s*<pre>(.*?)<\/pre>/sg) { my $t = plain($2); if ($t =~ $looks{$t[0]}) { add("$n $ver", $t[0], $t); $found = 1 } }
  push @errors, "Rust: no $t[0] text for $v" unless $found; push @rows, [$n, $ver, $lic, $t[0], "https://crates.io/crates/$n/$ver", 'inside the Rust standard library', plain($a // '') =~ s/\s*<[^>]*>//gr, 'COPYRIGHT-library.html'] }

# --- Parts of the original game that need a notice ----------------------------
if ($game) { add('Lua 5.1 (inside the original game)', 'MIT', slurp("$here/texts/lua-5.1-MIT.txt")); add('zlib (inside the original game)', 'Zlib', slurp("$here/texts/zlib.txt"));
  push @flags, 'The program contains the translated code of the original game (Conquest.exe) and of its video library (binkw32.dll). No open-source licence covers that; see RELEASE.md.' }

# --- Is the program at hand what the list describes? --------------------------
if ($program) { my $e = slurp($program);
  my %seen; $seen{$1} = 1 while $e =~ /(?:[\\\/]registry[\\\/]src[\\\/][^\\\/]+|\blib)[\\\/]([A-Za-z0-9_.+-]+?-\d+\.\d+\.\d+[^\\\/]*)[\\\/]/g;
  my %listed = map { ("$_->[0]-$_->[1]" => 1) } @rows; for (sort keys %seen) { push @errors, "the program names $_, which is not in the list" unless $listed{$_} }
  push @flags, 'The program contains folder names of the PC it was built on (' . (() = $e =~ /[A-Za-z]:[\\\/]+Users[\\\/]/g) . ' places), with the Windows user name in them.' if $e =~ /[A-Za-z]:[\\\/]+Users[\\\/]/;
  push @flags, 'The program needs VCRUNTIME140.dll, which many PCs lack: it was built without +crt-static.' if $e =~ /VCRUNTIME140\.dll/i;
  print scalar(keys %seen), " libraries name themselves in the program\n" }

# --- Write -------------------------------------------------------------------
my $line = '=' x 78; my $n = @rows;
my $o = "$title\nNotices for the work of others\n$line\n\nThis program contains free software written by many people. They allow anyone\nto use and pass it on, and ask that their names and terms travel with it. That\nis what this file is for: please keep it together with the program.\n\n";
$o .= "\"The Lord of the Rings: Conquest\", its name and everything in it belong to their\nowners. This program is not made, supported or approved by them. None of the\ngame's files are included.\n\n";
$o .= "This program was made by translating the original game's own program, so it\nalso holds work that belongs to the game's makers and to the companies whose\nparts they used. The terms in this file do not cover that work.\n\n" if $game;
$o .= "PART 1: THE LIBRARIES ($n)\n$line\n\n"; $o .= sprintf("%-28s %-10s %s\n", 'Name', 'Version', 'Terms used here');
$o .= sprintf("%-28s %-10s %s\n", @{$_}[0,1,3]) for @rows;
$o .= sprintf("%-28s %-10s %s\n", @$_) for $game ? (['Lua, inside the game','5.1','MIT'],['zlib, inside the game','','Zlib']) : ();
$o .= "\nSource of each library: https://crates.io/crates/NAME/VERSION\nSource of Rust: https://www.rust-lang.org\nThe libraries are used unchanged.\n" . (%nameless ? "\nMade by, where the terms below name nobody:\n" . join("", map { "  $_: $nameless{$_}\n" } sort keys %nameless) : "") . "\nPART 2: THEIR TERMS (" . scalar(@order) . " texts)\n$line\n";
my $i = 0; for (@order) { my $t = $text{$_}; $i++; my $who = join ', ', @{$t->{who}}; my $w = ''; my $l = "$i. For:"; for (split / /, $who) { if (length("$l $_") > 78) { $w .= "$l\n"; $l = "   $_" } else { $l .= " $_" } } $o .= "\n$line\n$w$l\n$line\n\n$t->{text}" }
mkdir $out unless -d $out; write_file("$out/THIRD-PARTY-NOTICES.txt", $o);
write_file("$out/LIBRARIES.tsv", join('', map { join("\t", @$_) . "\n" } ['Name','Version','Licence','Taken','Source','Repository','Authors','Texts from'], @rows) . "\nHelpers while building, not in the program\n" . join('', map { my $p = $pack{$_}; join("\t", split(/ /, $_), $p->{license} // '') . "\n" } grep { $pack{$_} && $pack{$_}{source} } sort keys %all));
write_file("$out/FLAGS.txt", join('', map { "LOOK: $_\n" } @flags) . join('', map { "ERROR: $_\n" } @errors) || "nothing\n");
printf "%s: %d libraries, %d own parts, %d texts, %d flags, %d errors\n", $title, $n, $own, scalar @order, scalar @flags, scalar @errors;
print "  LOOK: $_\n" for @flags; print "  ERROR: $_\n" for @errors; exit(@errors ? 1 : 0);
