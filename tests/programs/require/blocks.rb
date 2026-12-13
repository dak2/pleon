def blk_upto(n)
  i = 0
  while i < n
    yield i
    i += 1
  end
end

def blk_fold(xs, init)
  acc = init
  xs.each { |x| acc = yield(acc, x) }
  acc
end

def blk_twice(&blk)
  blk.call
  blk.call
end

def blk_relay(n, &blk)
  blk_upto(n, &blk)
end
