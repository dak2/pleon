# Adapted from ruby/ruby-bench benchmarks/setivar.rb (MIT, Copyright (c) 2020-present
# Shopify Inc.): one run without the harness, printing what it computes.

class SetivarBench
  attr_reader :levar

  def initialize
    @v0 = 1
    @v1 = 2
    @v3 = 3
    @levar = 1
  end

  def set_value_loop
    # 1M
    i = 0
    while i < 1000000
      # 10 times to de-emphasize loop overhead
      @levar = i
      @levar = i
      @levar = i
      @levar = i
      @levar = i
      @levar = i
      @levar = i
      @levar = i
      @levar = i
      @levar = i
      i += 1
    end
  end
end

obj = SetivarBench.new
obj.set_value_loop
puts obj.levar
