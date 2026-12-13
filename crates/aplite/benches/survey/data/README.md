# Sampling fixtures

Ruben Heradio and David Fernandez-Amoros, [SAT Instances for Testing Random
Samplers' Uniformity](https://doi.org/10.5281/zenodo.4514919), Zenodo, 2021.
The nine CNF data files are licensed under
[CC BY 4.0](https://creativecommons.org/licenses/by/4.0/).

Each `NAME.cnf` comes from `NAME.zip` in that record, member
`NAME/bool_formula/NAME.dimacs`. Line endings and whitespace were normalized,
comments other than independent support were removed and attribution was
added. Clauses, including duplicates, are unchanged.

Expected counts were computed independently of Aplite by recursively fixing
unit literals, branching on an unfixed variable and counting all assignments
of free variables at satisfied leaves. For s27 and s298 we also have the
smaller input space in the `c ind` lines. Enumerating those inputs and
propagating the gates yields either a conflict or a unique complete assignment
for each input. We used this enumeration for the circuit counts, including
the 131,072 inputs of s298.
