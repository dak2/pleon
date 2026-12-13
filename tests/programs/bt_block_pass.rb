def bt_inner
  yield 0
end

def bt_outer(&blk)
  bt_inner(&blk)
end

bt_outer { |x| puts 1 / x }
