def run
  -> { yield }
end
m = ->(x) { next x }
n = ->(x = 1) { x }
