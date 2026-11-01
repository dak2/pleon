def keep(&blk)
  b = blk
end

def reassign(&blk)
  blk = nil
end

def in_lambda(&blk)
  f = -> { blk.call }
end

def shadow(&blk)
  [1].each { |blk| puts blk }
end

def no_block(&nil)
end
