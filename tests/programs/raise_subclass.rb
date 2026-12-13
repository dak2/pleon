class LayerError < StandardError
end

class DbError < LayerError
end

def raise_connect(retries)
  raise DbError, "no route after #{retries}" if retries > 2
  retries
end

[1, 3].each { |n| puts raise_connect(n) }
