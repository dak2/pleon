def bignum_index_bump(a, b)
  a[b] += 1
end

bignum_index_bump([1], 2**70)
