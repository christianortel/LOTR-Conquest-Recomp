# peek.pl <log.txt> : the players that one copy of the game had in its memory.
# The log has a line of them whenever something changed (CONQUEST_PEEK, see journey.sh). This prints
# the last moment with the most players in an army: "Anna army 2, Ben army 1", in the order of the
# alphabet. The same battle has the same players in the same armies in every copy.
use strict;
use warnings;
my ($best, $most) = ("nobody", 0);
while (my $line = <>) {
    my %value = $line =~ /cd7f20\+(\S+?)=([0-9a-f]+|-)/g or next;
    my ($in_army, @players) = (0);
    for my $player (qw(24 28 2c 30)) {
        # A copy keeps the name of its own player elsewhere than those of the others.
        my ($name) = grep { defined && !/^(0|-)$/ } @value{"$player+1ca4", "$player+84+ac"};
        next unless $name;
        my $army = $value{"$player+1ca0"} // "-";
        $in_army++ if $army !~ /^(0|-)$/;
        # The first four letters, the last of them in front.
        my $letters = reverse pack "H*", sprintf "%08x", hex $name;
        $letters =~ s/[^ -~]//g;
        push @players, "$letters army $army";
    }
    my $much = 100 * @players + $in_army;
    ($best, $most) = (join(", ", sort @players), $much) if @players && $much >= $most;
}
print "$best\n";
